//! Ordered connection edits may pause inside Lua. Continue servicing
//! client replies, terminal streams and keepalives on the same socket.
use super::{close, first, keepalive, send};
use crate::ipc::AsyncStream;
use crate::rex::{Error, MAX_MESSAGE, Result, host::Host, peers::Connection, required};
use futures_util::{SinkExt, StreamExt, stream::FuturesUnordered};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::frame::coding::CloseCode},
};

pub(super) async fn control<S: AsyncStream>(
    mut ws: WebSocketStream<S>,
    host: Arc<Host>,
    principal: Value,
) -> Result<()> {
    let hello = match first(&mut ws).await? {
        Message::Text(s) if s.len() <= 512 => serde_json::from_str(&s)?,
        _ => return send(&mut ws, close(CloseCode::Protocol, "invalid hello")).await,
    };
    let (mut c, welcome) = match host.hello(&hello, principal).await {
        Ok(pair) => pair,
        Err(_) => return send(&mut ws, close(CloseCode::Policy, "unsupported hello")).await,
    };
    let mut previous = hello["reconnect_token"]
        .as_str()
        .filter(|_| welcome["client"]["resumed"] == true)
        .map(str::to_owned);
    let result = exchange(&mut ws, &host, &mut c, welcome, &mut previous).await;
    host.leave(c, matches!(result, Ok(true)), previous).await;
    result.map(|_| ())
}

async fn script(
    host: &Arc<Host>,
    mut current: Connection,
    mut request: Value,
    started: u64,
    after: Option<Value>,
) -> (Connection, Value, u64, Result<Value>) {
    let id = request["id"].take();
    let method = request["method"].as_str().expect("validated request");
    let mut result = host.call(&mut current, method, &request["payload"]).await;
    if method == "client.action"
        && let (Some(after), Ok(v)) = (after, &mut result)
    {
        v["ordered_after"] = after;
    }
    (current, id, started, result)
}

// Only ordered calls advance the predecessor returned by client.action.
// A failed edit still occupies its place in the connection's sequence.
fn ordered(method: &str) -> bool {
    matches!(
        method,
        "block.close"
            | "block.event"
            | "client.action"
            | "client.key"
            | "focus_history.reverse"
            | "session.close_layer"
            | "session.close_window"
            | "session.detach_block"
            | "session.disown_block"
            | "session.float_block"
            | "session.focus_block"
            | "session.focus_direction"
            | "session.focus_next_pane"
            | "session.focus_next_window"
            | "session.focus_previous_pane"
            | "session.focus_previous_window"
            | "session.focus_window"
            | "session.move_block"
            | "session.mpx_break_pane"
            | "session.move_window"
            | "session.new_layer"
            | "session.new_split"
            | "session.new_window"
            | "session.own_block"
            | "session.set_layer_state"
            | "session.swap_blocks"
            | "session.zoom_block"
    )
}

// Other methods can change connection subscriptions or rely on an edit
// that a key just requested. Hold these until the running action finishes.
fn independent(method: &str) -> bool {
    method.starts_with("com.superlogical.terminal.")
        || matches!(
            method,
            "client.reply"
                | "client.perform"
                | "client.list"
                | "client.inspect"
                | "session.list"
                | "session.view"
                | "server.status"
                | "server.stop"
                | "data.connect"
                | "client.keymap"
        )
}

async fn exchange<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    host: &Arc<Host>,
    c: &mut Connection,
    welcome: Value,
    previous: &mut Option<String>,
) -> Result<bool> {
    let mut events = host.events.subscribe();
    let mut stop = host.stop.subscribe();
    send(ws, Message::text(welcome.to_string())).await?;
    // Prompt even a read-only client to confirm receipt of its new token.
    if previous.is_some() {
        send(ws, Message::Ping("1".into())).await?;
    }
    let mut seq = 0u64;
    let mut last_ordered = None;
    let mut pending = FuturesUnordered::new();
    let mut scripts = FuturesUnordered::new();
    let mut queued = VecDeque::new();
    let mut bytes = 0;
    let mut ping = keepalive();
    let mut missed = 0;
    loop {
        let request: Value = if scripts.is_empty()
            && let Some((request, size)) = queued.pop_front()
        {
            bytes -= size;
            request
        } else {
            let msg = tokio::select! {
                _=async {let _=stop.wait_for(|v|*v).await;}=>return Ok(true),
                _=ping.tick()=>{
                    if missed>=3 {send(ws,close(CloseCode::Away,"keepalive timeout")).await?;return Ok(false)}
                    send(ws,Message::Ping(Default::default())).await?;
                    missed+=1;
                    continue;
                }
                Some((started,(id,result)))=pending.next(),if !pending.is_empty()=>{
                    respond(ws,started,&id,result).await?;
                    continue;
                }
                Some((updated,id,started,result))=scripts.next(),if !scripts.is_empty()=>{
                    *c=updated;
                    respond(ws,started,&id,result).await?;
                    continue;
                }
                event=events.recv()=>{
                    let Ok(event)=event else {
                        send(ws,close(CloseCode::Again,"event backlog exceeded")).await?;
                        return Ok(false)
                    };
                    if c.accepts(&event) {
                        seq+=1;
                        let frame=json!({"type":"event","seq":seq,"payload":event.payload});
                        send(ws,Message::text(frame.to_string())).await?;
                    }
                    continue;
                }
                msg=ws.next()=>msg,
            };
            let Some(msg) = msg else { return Ok(false) };
            let msg = msg?;
            if matches!(msg, Message::Text(_) | Message::Pong(_)) {
                *previous = None;
                missed = 0;
            }
            let text = match msg {
                Message::Text(s) => s,
                Message::Pong(_) | Message::Ping(_) => continue,
                Message::Close(_) => {
                    let _ = ws.flush().await;
                    return Ok(true);
                }
                _ => {
                    send(ws, close(CloseCode::Unsupported, "expected text")).await?;
                    return Ok(true);
                }
            };
            let request: Value = serde_json::from_str(&text)?;
            let id = required(&request, "id")?;
            if request["type"] != "request" {
                return Err(Error::bad("expected request"));
            }
            let method = required(&request, "method")?;
            if id.len() > 256 {
                return Err(Error::bad("request ID too long"));
            }
            if !scripts.is_empty() && !independent(method) {
                if queued.len() >= 64 || bytes + text.len() > 2 * MAX_MESSAGE {
                    respond(
                        ws,
                        seq,
                        &request["id"],
                        Err(Error::conflict("too many queued requests")),
                    )
                    .await?;
                } else {
                    bytes += text.len();
                    queued.push_back((request, text.len()));
                }
                continue;
            }
            request
        };
        let method = required(&request, "method")?;
        if method == "client.perform" {
            if pending.len() >= 32 {
                respond(
                    ws,
                    seq,
                    &request["id"],
                    Err(Error::conflict("too many outstanding client calls")),
                )
                .await?;
            } else {
                let ask = host.perform(c.id.clone(), request);
                pending.push(async move { (seq, ask.await) });
            }
            continue;
        }
        let after = if ordered(method) {
            last_ordered.replace(request["id"].clone())
        } else {
            None
        };
        if method == "client.key"
            || method == "client.action"
                && request["payload"]["action"]
                    .as_str()
                    .is_some_and(|name| !name.contains('.'))
        {
            scripts.push(script(host, c.clone(), request, seq, after));
            continue;
        }
        let mut result = host.call(c, method, &request["payload"]).await;
        if method == "client.action"
            && let (Some(after), Ok(v)) = (after, &mut result)
        {
            v["ordered_after"] = after;
        }
        let stop = method == "server.stop" && result.is_ok();
        respond(ws, seq, &request["id"], result).await?;
        if stop {
            host.stop.send_replace(true);
            return Ok(true);
        }
    }
}

async fn respond<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    seq: u64,
    id: &Value,
    result: Result<Value>,
) -> Result<()> {
    let mut response = json!({"type":"response","id":id,"seq":seq});
    match result {
        Ok(value) => response["payload"] = value,
        Err(e) => response["error"] = json!(e),
    }
    let mut text = response.to_string();
    if text.len() > MAX_MESSAGE {
        text = json!({"type":"response","id":id,"seq":seq,
           "error":{"code":"resource_exhausted","status":413,"message":"response too large"}})
        .to_string();
    }
    send(ws, Message::text(text)).await
}

//! Adapt the native replay-plus-subscribe operation to Rex's binary stream.
//! Each pane has a bounded output subscription independent of control.
use super::Result;
use super::data::{Boundary, Cancel, Channel, Reject, apc};
use super::host::Host;
use super::server::{close, first, send};
use crate::client::Client;
use crate::ipc::AsyncStream;
use crate::protocol::{ResizeSource, StreamEvent};
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::frame::coding::CloseCode},
};

pub(super) async fn serve<S: AsyncStream>(
    mut ws: WebSocketStream<S>,
    host: Arc<Host>,
    protocol: &str,
    user: u32,
) -> Result<()> {
    let attempt = match first(&mut ws).await {
        Ok(Message::Binary(b)) => {
            host.streams
                .lock()
                .await
                .open_for(&b, user, Instant::now(), protocol)
        }
        _ => Err(Reject::Malformed),
    };
    let mut channel = match attempt {
        Ok(c) => c,
        Err(reason) => return reject(&mut ws, reason).await,
    };
    let outcome = if let Some(job) = channel.file.take() {
        super::copy::serve(&mut ws, &host, &mut channel, job)
            .await
            .map(|()| true)
    } else {
        start(&mut ws, &host, &mut channel).await
    };
    let retain = protocol == super::TERMINAL && !matches!(outcome, Ok(true));
    host.streams
        .lock()
        .await
        .close(&channel, Instant::now(), retain);
    if protocol == super::TERMINAL || channel.reflow {
        let finish = match outcome {
            Ok(true) => Some(close(CloseCode::Normal, "")),
            Err(_) => Some(close(CloseCode::Error, "data provider failed")),
            _ => None,
        };
        if let Some(end) = finish {
            let _ = send(&mut ws, end).await;
        }
    }
    outcome.map(|_| ())
}

async fn reject<S: AsyncStream>(ws: &mut WebSocketStream<S>, reason: Reject) -> Result<()> {
    let code = match reason {
        Reject::Lost | Reject::Limit => CloseCode::Again,
        Reject::Malformed => CloseCode::Protocol,
        Reject::Internal => CloseCode::Error,
        _ => CloseCode::Policy,
    };
    send(ws, Message::binary(vec![0x82, reason as u8])).await?;
    send(ws, close(code, "data handshake rejected")).await
}

type Shared = Arc<Mutex<super::session::Session>>;

struct Feed {
    bytes: Vec<u8>,
    cursor: u64,
    output: tokio::sync::mpsc::Receiver<StreamEvent>,
    pending: Changes,
}

/// Hold the latest size and colors until a safe insertion point. On
/// reconnect these are derived from the last state delivered on the wire.
struct Changes {
    size: (u16, u16),
    resize: Option<ResizeSource>,
    theme: Option<Arc<Value>>,
}

impl Changes {
    fn append(&mut self, c: &mut Channel, bytes: &mut Vec<u8>) {
        if let Some(ResizeSource { cell, owner }) = self.resize.take() {
            c.display.size = self.size;
            c.display.cell = cell;
            bytes.extend(apc(c.nonce, &resize(self.size, cell, owner.as_deref())));
        }
        if let Some(theme) = self.theme.take() {
            bytes.extend(apc(c.nonce, &theme));
            c.display.theme = Some(theme);
        }
    }
}

async fn prepare(host: &Host, session: &Shared, c: &mut Channel) -> Result<Option<Feed>> {
    let feed = subscribe(host, session, c).await?;
    if feed.is_none() && c.offset.is_none() {
        // A simultaneous split or resize may invalidate a fresh snapshot.
        // No bytes have left the server, so it is safe to take one more.
        return subscribe(host, session, c).await;
    }
    Ok(feed)
}

/// Subscribe before checking the current cursor. Changes up to the check
/// are validated against the checkpoint, later ones arrive on the stream.
async fn subscribe(host: &Host, session: &Shared, c: &mut Channel) -> Result<Option<Feed>> {
    let (mut client, target, cell, instance) = {
        let s = session.lock().await;
        let Ok(b) = s.block(&c.source.block) else {
            return Ok(None);
        };
        let (client, instance) = match s.client.daemon() {
            Some(state) => (Client::local(state.clone()), None),
            None => (
                Client::connect(&s.endpoint).await?,
                Some(s.tree.instance.clone()),
            ),
        };
        (
            client,
            b.target(),
            b.cell.unwrap_or(super::DEFAULT_CELL),
            instance,
        )
    };
    if let Some(instance) = instance {
        let tree = client.session_tree().await?;
        if tree.instance != instance || !tree.panes.iter().any(|(_, id)| format!("%{id}") == target)
        {
            return Ok(None);
        }
    }
    let (mut bytes, cursor, generation, size) = if let Some(offset) = c.offset {
        (Vec::new(), offset, c.display.generation, c.display.size)
    } else {
        let (snapshot, at) = client.terminal_snapshot(&target, cell).await?;
        c.display.boundary = at.boundary;
        (snapshot, at.next, at.generation, at.size)
    };
    let output = client.watch(Some((target.clone(), cursor))).await?;
    let mut s = session.lock().await;
    let now = s.client.terminal_position(&target).await?;
    // Never reflow old output at a new width, splice different programs
    // together, or skip bytes lost from the ring. A resize precisely at the
    // cursor is safe since no intervening output needs the prior dimensions.
    if now.generation != generation
        || (c.reflow
            && (now.size.0 != size.0
                || (c.display.generation != 0 && c.display.generation != generation)))
        || !(now.oldest..=now.next).contains(&cursor)
        || now.resized_at.is_some_and(|at| at > cursor)
    {
        return Ok(None);
    }
    let b = s.block(&c.source.block)?;
    let metrics = b.cell.unwrap_or(super::DEFAULT_CELL);
    let resize = c.offset.is_none() || now.size != c.display.size || metrics != c.display.cell;
    let mut pending = Changes {
        size: now.size,
        resize: resize.then(|| ResizeSource {
            cell: metrics,
            owner: b.claims.owner().map(str::to_owned),
        }),
        theme: b
            .theme
            .clone()
            .filter(|v| c.display.theme.as_ref() != Some(v)),
    };
    // The initial metadata follows the snapshot envelope, before any
    // raw output. A resume can be partway through a command on the wire.
    if c.offset.is_none() || c.display.boundary == Boundary::Ground {
        pending.append(c, &mut bytes);
    }
    if c.display.generation == 0 || c.offset.is_some() {
        c.display.generation = generation;
        host.streams.lock().await.activate(c);
        host.check_soon(&mut s, &c.source.block, true);
    }
    Ok(Some(Feed {
        bytes,
        cursor,
        output,
        pending,
    }))
}

async fn start<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    host: &Host,
    c: &mut Channel,
) -> Result<bool> {
    let Ok(session) = host.get(&c.source.session).await else {
        reject(ws, Reject::Unknown).await?;
        return Ok(true);
    };
    if c.source.data_ref != "terminal" {
        reject(ws, Reject::Unknown).await?;
        return Ok(true);
    }
    let Some(mut feed) = prepare(host, &session, c).await? else {
        reject(ws, Reject::Lost).await?;
        return Ok(true);
    };
    send(ws, Message::binary(c.welcome.to_vec())).await?;
    let mut unconfirmed = c.offset.is_some();
    if unconfirmed {
        send(ws, Message::Ping("1".into())).await?;
    }
    if !c.replay.is_empty() {
        send(ws, Message::Binary(std::mem::take(&mut c.replay))).await?;
    }
    feed.publish(ws, host, c).await?;
    let mut stop = host.stop.subscribe();
    let mut ping = super::server::keepalive();
    let mut missed = 0;
    let mut ended = false;
    loop {
        tokio::select! {
            _=async {let _=stop.wait_for(|v|*v).await;}=>{
                send(ws,close(CloseCode::Away,"data provider canceled")).await?;
                return Ok(true)
            },
            revoked=&mut c.cancelled=>{
                let msg=match revoked {
                    Err(_) => close(4000.into(),"block closed"),
                    Ok(Cancel::Replaced) => close(CloseCode::Away,"data provider canceled"),
                    Ok(Cancel::Restarted) => close(CloseCode::Again,"terminal restarted"),
                };
                send(ws,msg).await?;
                return Ok(true)
            },
            _=ping.tick()=>{
                if missed>=3 {
                    send(ws,close(CloseCode::Away,"keepalive timeout")).await?;
                    return Ok(false)
                }
                send(ws,Message::Ping(Default::default())).await?;
                missed+=1;
            },
            input=ws.next()=>match input {
                Some(Ok(Message::Close(frame)))=>return Ok(frame.is_some_and(|f|f.code==CloseCode::Normal)),
                Some(Ok(Message::Pong(_)))=>{
                    missed=0;
                    if unconfirmed {
                        host.streams.lock().await.acknowledge(c);
                        unconfirmed = false;
                    }
                    continue
                },
                Some(Ok(_))=>continue,
                _=>return Ok(false),
            },
            event=feed.output.recv(), if !ended=>match event {
                Some(change)=>{
                    if !feed.apply(ws, host, &session, c, change).await? {
                        send(ws,close(CloseCode::Again,"data reconnect required")).await?;
                        return Ok(true)
                    }
                }
                // Retained exited panes still receive size and theme
                // changes. A respawn invalidates the old channel via cancel.
                None if c.display.exited=>{ended=true;continue}
                None=>return Ok(true),
            },
        }
    }
}

impl Feed {
    async fn publish<S: AsyncStream>(
        &mut self,
        ws: &mut WebSocketStream<S>,
        host: &Host,
        c: &Channel,
    ) -> Result<()> {
        let bytes = std::mem::take(&mut self.bytes);
        transmit(ws, host, c, bytes.into(), Some(self.cursor)).await
    }

    /// Send the authoritative grid on the same channel, including any
    /// partial escape sequence at the new cursor. Skip intermediate sizes
    /// in a continuous drag by collecting one frame's worth of changes.
    async fn reflow<S: AsyncStream>(
        &mut self,
        ws: &mut WebSocketStream<S>,
        host: &Host,
        session: &Shared,
        c: &mut Channel,
    ) -> Result<bool> {
        tokio::time::sleep(std::time::Duration::from_millis(16)).await;
        let Some(next) = prepare(host, session, c).await? else {
            return Ok(false);
        };
        *self = next;
        send(ws, Message::Binary(Bytes::new())).await?;
        self.publish(ws, host, c).await?;
        Ok(true)
    }

    async fn apply<S: AsyncStream>(
        &mut self,
        ws: &mut WebSocketStream<S>,
        host: &Host,
        session: &Shared,
        c: &mut Channel,
        event: StreamEvent,
    ) -> Result<bool> {
        match event {
            StreamEvent::Output { next, .. } if next <= self.cursor => return Ok(true),
            StreamEvent::Output {
                data, offset, next, ..
            } if offset == self.cursor => {
                self.cursor = next;
                c.display.boundary.advance(data.as_bytes());
                transmit(
                    ws,
                    host,
                    c,
                    Bytes::copy_from_slice(data.as_bytes()),
                    Some(next),
                )
                .await?;
            }
            StreamEvent::Lagged | StreamEvent::Output { .. } => return Ok(false),
            StreamEvent::Resized { cols, .. } if c.reflow && cols != c.display.size.0 => {
                return self.reflow(ws, host, session, c).await;
            }
            // Changes are ordered with pane output. Sampling the current
            // owner here would race the next resize from another device.
            StreamEvent::Resized {
                cols, rows, source, ..
            } => {
                self.pending.size = (cols, rows);
                self.pending.resize = Some(match source {
                    Some(viewer) => viewer,
                    None => properties(session, &c.source.block).await?,
                });
            }
            StreamEvent::Themed { theme, .. } => self.pending.theme = Some(theme),
            StreamEvent::Exit { code, .. } if !c.display.exited => {
                let mut msg = apc(
                    c.nonce,
                    &json!({"type":"child_exited","exit_code":code.unwrap_or(-1)}),
                );
                if c.display.boundary != Boundary::Ground {
                    msg.insert(0, 0x18);
                    c.display.boundary = Boundary::Ground
                }
                c.display.exited = true;
                transmit(ws, host, c, msg.into(), Some(self.cursor)).await?;
            }
            _ => return Ok(true),
        }
        if c.display.boundary == Boundary::Ground
            && (self.pending.resize.is_some() || self.pending.theme.is_some())
        {
            let mut bytes = Vec::new();
            self.pending.append(c, &mut bytes);
            transmit(ws, host, c, bytes.into(), Some(self.cursor)).await?;
        }
        Ok(true)
    }
}

async fn properties(session: &Shared, id: &str) -> Result<ResizeSource> {
    let s = session.lock().await;
    let b = s.block(id)?;
    Ok(ResizeSource {
        cell: b.cell.unwrap_or(super::DEFAULT_CELL),
        owner: b.claims.owner().map(str::to_owned),
    })
}

fn resize((cols, rows): (u16, u16), (cw, ch): (u16, u16), owner: Option<&str>) -> Value {
    json!({"type":"resize","cols":cols,"rows":rows,"cell_width_px":cw,"cell_height_px":ch,"owner":owner})
}

async fn transmit<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    host: &Host,
    c: &Channel,
    mut bytes: Bytes,
    offset: Option<u64>,
) -> Result<()> {
    while !bytes.is_empty() {
        let n = bytes.len().min(65536);
        let frame = bytes.split_to(n);
        send(ws, Message::Binary(frame.clone())).await?;
        if !c.reflow {
            host.streams.lock().await.delivered(
                c,
                &frame,
                if bytes.is_empty() { offset } else { None },
            );
        }
    }
    Ok(())
}

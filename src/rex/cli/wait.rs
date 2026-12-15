use super::{Args, Control, Error, Result, lookup};
use serde_json::{Value, json};
use tokio::time::timeout;

pub(super) async fn for_target(
    a: &Args,
    c: &mut Control,
    ids: Value,
    json_output: bool,
) -> Result<i32> {
    let future = ending(c, &ids);
    let payload = if let Some(for_time) = a.get("for") {
        timeout(Args::duration(for_time)?, future)
            .await
            .map_err(|_| Error::internal("wait timed out"))??
    } else {
        future.await?
    };
    if json_output {
        println!("{payload}")
    }
    if ids["block_id"].is_string() {
        return Ok(payload["exit_code"]
            .as_u64()
            .map_or(1, |n| (n & 255) as i32));
    }
    Ok(0)
}

async fn ending(c: &mut Control, ids: &Value) -> Result<Value> {
    let block = ids["block_id"].is_string();
    let window = ids["window_id"].is_string();
    // The subscription was established before creation / inspection, so
    // even very short jobs whose pane has disappeared can have a queued exit.
    if block {
        match lookup::terminal_call(c, ids, "process", json!({})).await {
            Ok(status) if status["last_exit"].is_object() => return Ok(status["last_exit"].clone()),
            Err(e) if e.status != 404 => return Err(e),
            _ => (),
        }
    }
    loop {
        let msg = c.next_event().await?;
        let notice = &msg["payload"];
        let p = &notice["payload"];
        if p["session_id"] != ids["session_id"] {
            continue;
        }
        if notice["type"] == "session_destroyed" {
            return Ok(p.clone());
        }
        let event = &p["event"];
        let body = &event["payload"];
        if block && body["block_id"] == ids["block_id"] {
            if body["name"] == "child_exited" {
                return Ok(body["payload"].clone());
            }
            if event["type"] == "block_closed" {
                return Ok(body.clone());
            }
        }
        if window && event["type"] == "window_closed" && ids["window_id"] == body["window_id"] {
            return Ok(body.clone());
        }
        if window && event["type"] == "session_view_changed" {
            let view = c
                .call("session.view", json!({"session_id":ids["session_id"]}))
                .await?;
            if !view["windows"]
                .as_array()
                .is_some_and(|ws| ws.iter().any(|w| w["window_id"] == ids["window_id"]))
            {
                return Ok(json!({"window_id":ids["window_id"]}));
            }
        }
    }
}

pub(super) async fn events(a: &Args, c: &mut Control) -> Result<i32> {
    let sid = if a.get("session").is_some() {
        let sid = lookup::session(a, c, None).await?;
        lookup::attach(c, &sid).await?;
        Some(sid)
    } else {
        c.call("session.attach_all", json!({"event_scope":"all"}))
            .await?;
        None
    };
    loop {
        let msg = c.next_event().await?;
        let event = &msg["payload"];
        let p = &event["payload"];
        if let Some(sid) = &sid
            && p["session_id"] != *sid
        {
            continue;
        }
        let kind = event["type"].as_str().unwrap_or_default();
        let name = p["event"]["type"].as_str().unwrap_or(kind);
        if !a.flag("all") && name.starts_with("client_") {
            continue;
        }
        if a.flag("json") {
            println!("{event}")
        } else {
            println!("{name}  {p}")
        }
    }
}

mod directories;
pub(super) mod process;
use super::host::Host;
use super::input;
use super::ownership::SizeRequest;
use super::peers::Connection;
use super::session::{Block, Session};
use super::{Error, Result, required};
use crate::protocol::{NodeInfo, NodeRequest, Request, Response, TerminalOp};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Arc;

const CHUNK: usize = 960 * 1024;

#[derive(Default)]
pub(super) struct Captures {
    counter: u64,
    blobs: VecDeque<(u64, String, String)>,
}

impl Captures {
    fn store(&mut self, bid: &str, text: String, args: &Value) -> Result<Value> {
        let max = limit(args)?;
        let part = chunk(&text, if max == 0 { CHUNK } else { max });
        if part.len() == text.len() {
            return Ok(json!({"content":text}));
        }
        if max == 0 || text.len() > 16 * 1024 * 1024 {
            return Err(Error {
                code: "too_large",
                message: "capture exceeds response limit".into(),
                status: 413,
            });
        }
        let mut response = json!({"content":part,"total":text.len()});
        response["id"] = json!(self.save(bid, text));
        Ok(response)
    }

    fn save(&mut self, bid: &str, text: String) -> u64 {
        self.counter += 1;
        self.blobs.push_back((self.counter, bid.into(), text));
        while self.blobs.len() > 8
            || self.blobs.iter().map(|(_, _, t)| t.len()).sum::<usize>() > 16 * 1024 * 1024
        {
            self.blobs.pop_front();
        }
        self.counter
    }

    fn selection(&mut self, bid: &str, payload: &mut Value) {
        if payload["bytes"].as_u64().unwrap_or(0) > 64 * 1024
            && let Some(Value::String(text)) =
                payload.as_object_mut().and_then(|v| v.remove("text"))
            && text.len() <= 16 * 1024 * 1024
        {
            payload["id"] = json!(self.save(bid, text));
        }
    }

    fn read(&self, bid: &str, args: &Value) -> Result<Value> {
        let id = args["id"]
            .as_u64()
            .ok_or_else(|| Error::bad("missing blob id"))?;
        let (_, _, text) = self
            .blobs
            .iter()
            .find(|(k, b, _)| *k == id && b == bid)
            .ok_or_else(|| Error::missing("blob not found"))?;
        let offset = args["offset"].as_u64().unwrap_or(0) as usize;
        let text_after = text
            .get(offset..)
            .ok_or_else(|| Error::bad("invalid blob offset"))?;
        let max = limit(args)?;
        let data = chunk(text_after, if max == 0 { CHUNK } else { max });
        Ok(json!({"id":id,"data":data,"total":text.len(),"eof":data.len()==text_after.len()}))
    }
}

fn limit(p: &Value) -> Result<usize> {
    match p.get("max_bytes") {
        None => Ok(0),
        Some(n) => n
            .as_u64()
            .map(|n| n.min(CHUNK as u64) as usize)
            .ok_or_else(|| Error::bad("invalid max_bytes")),
    }
}

/// The bound counts bytes after JSON escaping. Always advance by at least one scalar.
pub(super) fn chunk(text: &str, max: usize) -> &str {
    let mut used = 0;
    for (idx, ch) in text.char_indices() {
        used += match ch {
            '"' | '\\' | '\n' | '\r' | '\t' | '\x08' | '\x0c' => 2,
            '\0'..='\x1f' => 6,
            _ => ch.len_utf8(),
        };
        if used > max && idx > 0 {
            return &text[..idx];
        }
    }
    text
}

impl Host {
    pub async fn terminal(
        &self,
        c: &Connection,
        s: &mut Session,
        method: &str,
        p: &Value,
    ) -> Result<Value> {
        let bid = match p["block_id"].as_str() {
            Some(id) => id.to_owned(),
            None if method == "client.key" => s.active_block()?.id.clone(),
            _ => return Err(Error::bad("block_id is required")),
        };
        let action = match method {
            "block.method" => required(p, "method")?,
            _ => method
                .strip_prefix("com.superlogical.terminal.")
                .unwrap_or(method),
        };
        let block = match s.block(&bid) {
            Ok(b) => b,
            Err(_) if action == "process" => s
                .retired
                .iter()
                .find(|b| b.id == bid)
                .ok_or_else(|| Error::missing("block not found"))?,
            Err(e) => return Err(e),
        };
        if block.walkthrough.is_some() {
            return Err(Error::method(action));
        }
        let target = block.target();
        let args = &p["args"];
        match action {
            "write" => {
                let data = args["data"]
                    .as_str()
                    .ok_or_else(|| Error::bad("expected input text"))?;
                s.client.send_input(&target, data).await?;
                if data.contains(['\r', '\n', '\x03', '\x1a']) {
                    self.check_soon(s, &bid, false);
                }
                Ok(json!({"bytes_written":data.len()}))
            }
            "block.event" if matches!(p["event"]["type"].as_str(), Some("mouse" | "wheel")) => {
                self.mouse(s, &c.id, &bid, target, &p["event"]).await
            }
            "client.key" | "block.event" => {
                let response = input_event(s, &bid, &target, p, action == "client.key").await?;
                let key = if action == "client.key" {
                    &p["key"]
                } else {
                    &p["event"]["payload"]
                };
                if matches!(key["key"].as_str(), Some("enter" | "numpad_enter"))
                    || key["text"]
                        .as_str()
                        .is_some_and(|s| s.contains(['\r', '\n']))
                {
                    self.check_soon(s, &bid, false);
                }
                Ok(response)
            }
            "resize" => self.resize(s, &c.id, &bid, args).await,
            "set_theme" => {
                let theme = Arc::new(super::layout::theme(args)?);
                let block = s.block_mut(&bid)?;
                block.desired.entry(c.id.clone()).or_default().theme = Some(theme.clone());
                if block.claims.owner().is_none_or(|owner| owner == c.id) {
                    self.apply_theme(s, &bid, theme).await?;
                }
                Ok(json!({}))
            }
            "size" => {
                let info = s.client.status(&target).await?;
                Ok(size(s.block(&bid)?, &info))
            }
            "ports" => {
                let info = s.client.status(&target).await?;
                let block = s.block_mut(&bid)?;
                let ports = &block.tracking.get_or_insert_default().ports;
                Ok(ports.lock().await.refresh(info).await)
            }
            "program_resume_records" => self.program_records(&mut s.client, target).await,
            "process" => {
                let info = s.client.status(&target).await?;
                let home = self.opts.home.clone();
                tokio::task::spawn_blocking(move || process::report(&info, &home))
                    .await
                    .map_err(|e| Error::internal(e.to_string()))
            }
            "blob_read" => s.captures.read(&bid, args),
            "input_mode" | "title" | "pwd" | "format" | "modes" | "reset" | "clear"
            | "clipboard_read" | "program_status" => {
                let op = match action {
                    "title" => TerminalOp::Title,
                    "pwd" => TerminalOp::Pwd,
                    "input_mode" => TerminalOp::InputMode,
                    "format" if args.is_null() => TerminalOp::Format(Default::default()),
                    "format" => TerminalOp::Format(
                        serde_json::from_value(args.clone())
                            .map_err(|e| Error::bad(e.to_string()))?,
                    ),
                    "modes" => TerminalOp::Modes,
                    "program_status" => TerminalOp::ProgramStatus,
                    "clipboard_read" => {
                        let n = |k: &str| {
                            args.get(k)
                                .map(|v| {
                                    v.as_u64().ok_or_else(|| Error::bad(format!("invalid {k}")))
                                })
                                .transpose()
                        };
                        TerminalOp::ClipboardRead {
                            id: n("id")?,
                            offset: n("offset")?.unwrap_or(0) as usize,
                            max: limit(args)?,
                        }
                    }
                    "clear" => TerminalOp::Clear,
                    _ => TerminalOp::Reset,
                };
                match s
                    .client
                    .call(Request::Node(NodeRequest::Terminal { name: target, op }))
                    .await?
                {
                    Response::InputMode {
                        echo,
                        canonical,
                        signals,
                    } => Ok(json!({"echo":echo,"canonical":canonical,"signals":signals})),
                    Response::Capture(text) => s.captures.store(&bid, text, args),
                    Response::TerminalReport(Some(value)) => Ok(value),
                    Response::TerminalReport(None) => {
                        Err(Error::missing("clipboard write not found"))
                    }
                    Response::Ok => Ok(json!({})),
                    Response::Error(e) => Err(Error::bad(e)),
                    _ => Err(Error::internal("invalid terminal reply")),
                }
            }
            "list_dir" => {
                let cwd = s.client.get_cwd(&target).await?;
                directories::list(cwd, &self.opts.home, args).await
            }
            _ => Err(Error::method(action)),
        }
    }

    async fn mouse(
        &self,
        s: &mut Session,
        client: &str,
        bid: &str,
        target: String,
        event: &Value,
    ) -> Result<Value> {
        let payload = &event["payload"];
        let status = s.client.status(&target).await?;
        let modes = status.modes.unwrap_or_default();
        let size = status.size.unwrap_or_default();
        let cell = s.block(bid)?.cell.unwrap_or(super::DEFAULT_CELL);
        let wheel = event["type"] == "wheel";
        let input = input::mouse_in(payload, wheel, &modes, size, cell)?;
        let gesture = s.gestures.entry(client.into()).or_default();
        let route = if wheel {
            input::PointerRoute::Send
        } else {
            gesture.route(bid, payload, &modes)?
        };
        if route == input::PointerRoute::Send {
            if let Some(bytes) = input {
                s.client.send_bytes(&target, bytes).await?;
            }
        } else if route == input::PointerRoute::Select
            && let Some(selection) = gesture.update(bid, payload, std::time::Instant::now())
        {
            let op = TerminalOp::Selection(selection);
            let reply = s
                .client
                .call(Request::Node(NodeRequest::Terminal { name: target, op }))
                .await?;
            if let Response::TerminalReport(Some(mut payload)) = reply {
                let name = if payload.get("url").is_some() {
                    "url_clicked"
                } else {
                    s.captures.selection(bid, &mut payload);
                    "selection_copied"
                };
                self.block_event(&s.ids.id, bid, name, payload);
            }
        }
        Ok(json!({}))
    }

    pub(super) async fn apply_theme(
        &self,
        s: &mut Session,
        bid: &str,
        theme: Arc<Value>,
    ) -> Result<()> {
        let block = s.block(bid)?;
        let req = NodeRequest::Terminal {
            name: block.target(),
            op: TerminalOp::Theme(theme.clone()),
        };
        s.client.call_ok("set_theme", Request::Node(req)).await?;
        s.block_mut(bid)?.theme = Some(theme);
        Ok(())
    }

    async fn resize(
        &self,
        s: &mut Session,
        client: &str,
        bid: &str,
        args: &Value,
    ) -> Result<Value> {
        let block = s.block_mut(bid)?;
        let super::layout::TerminalSize { cols, rows, cell } =
            super::layout::TerminalSize::parse(args, "columns")?;
        let size = SizeRequest {
            cols,
            rows,
            cell: cell.or(block.cell).unwrap_or(super::DEFAULT_CELL),
            updated_at: time::OffsetDateTime::now_utc(),
        };
        block.desired.entry(client.to_string()).or_default().size = Some(size);
        if block.claims.owner().is_none_or(|c| c == client) {
            self.apply_size(s, bid, size, Some(client)).await?;
        }
        Ok(json!({}))
    }
}

async fn input_event(
    s: &mut Session,
    bid: &str,
    target: &str,
    p: &Value,
    key: bool,
) -> Result<Value> {
    use crate::keys::PhysicalInput;
    let kind = if key {
        "key"
    } else {
        required(&p["event"], "type")?
    };
    let payload = if key {
        &p["key"]
    } else {
        &p["event"]["payload"]
    };
    let event = match kind {
        "key" => PhysicalInput::Key(input::key(payload)?),
        "paste" => PhysicalInput::Paste(
            payload["text"]
                .as_str()
                .ok_or_else(|| Error::bad("missing text"))?
                .into(),
        ),
        "focus" => {
            let unfocused = match required(payload, "action")? {
                "in" => false,
                "out" => true,
                _ => return Err(Error::bad("invalid focus action")),
            };
            if s.block(bid)?.unfocused == unfocused {
                return Ok(json!({}));
            }
            PhysicalInput::Focus(!unfocused)
        }
        _ => return Err(Error::bad("unsupported input event")),
    };
    let req = Request::Node(NodeRequest::SendPhysical {
        name: target.into(),
        event,
    });
    s.client.call_ok("SendPhysical", req).await?;
    if kind == "focus" {
        s.block_mut(bid)?.unfocused = payload["action"] == "out";
    }
    Ok(if key {
        // "handled" means intercepted by a binding. An event that reached
        // the program (including an ignored release) was not intercepted.
        json!({"handled":false})
    } else {
        json!({})
    })
}

fn size(b: &Block, info: &NodeInfo) -> Value {
    let (cols, rows) = info.size.unwrap_or_default();
    let (w, h) = b.cell.unwrap_or(super::DEFAULT_CELL);
    let mut sizes: Vec<_> = b
        .desired
        .iter()
        .filter_map(|(client, pref)| Some((client, pref.size?)))
        .collect();
    sizes.sort_unstable_by_key(|(client, size)| (std::cmp::Reverse(size.updated_at), *client));
    let desired: Vec<_> = sizes
        .into_iter()
        .map(|(client, size)| {
            let updated = size
                .updated_at
                .format(&time::format_description::well_known::Rfc3339)
                .expect("current timestamp");
            json!({"client_id":client,"columns":size.cols,"rows":size.rows,"updated_at":updated})
        })
        .collect();
    json!({"columns":cols,"rows":rows,"cell_width_px":w,"cell_height_px":h,"owner":b.claims.owner(),"desired":desired})
}

use super::{Args, Control, Error, Result, api, create, lookup, movement, resources, wait};
use crate::rex::input;
use serde_json::json;

pub(super) async fn execute(a: &Args, c: &mut Control, connected: &super::Endpoint) -> Result<i32> {
    let (kind, n) = match a.word(0) {
        k @ ("session" | "window" | "block" | "client") => (k, 2),
        _ => ("", 1),
    };
    let cmd = a.word(n - 1);
    if !a.command.is_empty() && !matches!(cmd, "new" | "run" | "split") {
        return Err(Error::bad("unexpected command after --"));
    }
    match (kind, cmd) {
        ("session" | "", "new") | ("", "split" | "run") => create::create(a, c, cmd, n).await,
        ("window" | "block", "new") => create::create(a, c, kind, n).await,
        ("", "ls" | "list") => resources::list(a, c, "session").await,
        (_, "ls" | "list") => resources::list(a, c, kind).await,
        ("session" | "window" | "block" | "client", "inspect") => {
            resources::inspect(a, c, kind).await
        }
        ("session" | "window" | "block", "rename") => resources::rename(a, c, kind).await,
        ("session" | "", "kill") => resources::close(a, c, "session", n).await,
        ("window" | "block", "close") => resources::close(a, c, kind, n).await,
        ("session" | "window", "move") => movement::reorder(a, c, kind).await,
        ("window" | "block" | "", "focus") => movement::focus(a, c, n).await,
        ("block" | "", "zoom" | "swap" | "move" | "resize") => {
            movement::arrange(a, c, cmd, n).await
        }
        ("block", "types") => {
            let v = c.call("block_creator.list", json!({})).await?;
            super::output::inspect("types", v, a)
        }
        ("block", "call") => {
            let method = a.required(n)?;
            let args = api::body(a, n + 1)?;
            let mut ids = lookup::block(a, c, None).await?;
            lookup::check_method(c, &ids, method).await?;
            ids["method"] = json!(method);
            ids["args"] = args;
            let reply = c.call("block.method", ids).await.map_err(|e| {
                if e.code == "method_not_found" {
                    Error::internal(e.message)
                } else {
                    e
                }
            })?;
            api::result(&reply)
        }
        ("", "actions" | "keymap" | "do" | "config") => super::actions::run(a, c).await,
        ("", "api") => api::api(a, c).await,
        ("block", "stream") => stream(a, c, connected).await,
        ("", "whoami") => api::identity(a, c, connected).await,
        ("", "events") => wait::events(a, c).await,
        ("", "wait") => {
            let q = a.required(1)?;
            let kinds: &[&str] = if a.get("window").is_some() {
                &["block"]
            } else if a.get("session").is_some() {
                &["block", "window"]
            } else {
                &["block", "window", "session"]
            };
            let ids = lookup::pick(a, c, kinds, q).await?;
            wait::for_target(a, c, ids, a.flag("json")).await
        }
        _ => Err(Error::bad(format!("unknown command {}", a.words.join(" ")))),
    }
}

pub(super) enum Terminal<'a> {
    Capture,
    Send(Option<&'a str>),
    Keys(Vec<input::Chord>, &'a [&'a str]),
}

impl<'a> Terminal<'a> {
    pub(super) fn prepare(a: &'a Args) -> Result<Option<Self>> {
        let i = usize::from(a.word(0) == "block");
        Ok(Some(match a.word(i) {
            "capture" => {
                if let Some(f) = a.get("format")
                    && !matches!(f, "text" | "vt" | "html")
                {
                    return Err(Error::bad(format!(
                        "invalid format {f:?}: want text, html, or vt"
                    )));
                }
                Self::Capture
            }
            "send" => Self::Send(a.words.get(i + 1).map(String::as_str)),
            "send-key" => {
                let keys = a.words[i + 1..]
                    .iter()
                    .map(|s| input::Chord::parse(s))
                    .collect::<Result<_>>()?;
                let actions: &[&str] = match a.get("action") {
                    None => &["press", "release"],
                    Some("press") => &["press"],
                    Some("repeat") => &["repeat"],
                    Some("release") => &["release"],
                    Some(v) => return Err(Error::bad(format!("unknown key action {v:?}"))),
                };
                Self::Keys(keys, actions)
            }
            _ => return Ok(None),
        }))
    }

    pub(super) async fn execute(self, a: &Args, c: &mut Control) -> Result<i32> {
        let mut ids = lookup::block(a, c, None).await?;
        match self {
            Self::Capture => {
                let text = lookup::capture(c, &ids, a).await?;
                print!("{text}");
                if !text.ends_with('\n') {
                    println!()
                }
            }
            Self::Send(value) => {
                let text = match value {
                    Some(s) => s.to_string(),
                    None => api::read_text(std::io::stdin().lock())?,
                };
                lookup::terminal_call(c, &ids, "write", json!({"data":text})).await?;
            }
            Self::Keys(keys, actions) => {
                for key in keys {
                    for action in actions {
                        ids["key"] = key.report(action)?;
                        c.call("client.key", ids.clone()).await?;
                    }
                }
            }
        }
        Ok(0)
    }
}

pub(super) async fn stream(
    a: &Args,
    c: &mut Control,
    ep: &crate::rex::remote::Endpoint,
) -> Result<i32> {
    use crate::rex::{remote::Data, required};
    use tokio::io::AsyncWriteExt;
    let ids = lookup::block(a, c, Some(a.required(2)?)).await?;
    let reference = a.words.get(3).map(String::as_str).unwrap_or("terminal");
    let ticket = c
        .ticket(
            required(&ids, "session_id")?,
            required(&ids, "block_id")?,
            reference,
        )
        .await?;
    let mut data = Data::connect(ep, &ticket, c.timeout).await?;
    let mut stdout = tokio::io::stdout();
    loop {
        tokio::select! {
            chunk=data.next_chunk()=>{
                let Some(chunk)=chunk? else {break};
                stdout.write_all(&chunk).await?;
                stdout.flush().await?;
            }
            msg=c.next_event()=>{msg?;}
        }
    }
    data.close().await;
    Ok(0)
}

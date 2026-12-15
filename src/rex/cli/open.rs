//! Ask one app to handle a URL. Never launch a process on the server.
use super::{Args, Control, Error, Result, lookup, output, server};
use crate::rex::{required, workspace::Link};
use serde_json::json;

async fn destination(a: &Args, c: &mut Control) -> Result<(String, &'static str)> {
    if let Some(id) = lookup::client(a, c).await? {
        return Ok((id, "named client"));
    }
    let target = lookup::block(a, c, None).await;
    match target {
        Ok(ids) => {
            let result = c.call("session.describe_block", ids).await?;
            if let Some(owner) = result["block"]["owner"].as_str().filter(|s| !s.is_empty()) {
                return Ok((owner.into(), "pane owner"));
            }
        }
        Err(e)
            if e.status >= 500
                || ["session", "window", "block"]
                    .iter()
                    .any(|k| a.get(k).is_some()) =>
        {
            return Err(e);
        }
        _ => (),
    }
    let data = c.call("client.list", json!({"kinds":["app"]})).await?;
    let mut connected = data["clients"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            row["connection_state"]
                .as_str()
                .is_none_or(|s| s == "connected")
                && row["info"]["kind"] == "app"
        });
    let first = connected.next().ok_or_else(|| {
        Error::missing("client target default not found: no app client is connected")
    })?;
    if connected.next().is_some() {
        return Err(Error::bad(
            "several apps connected, select one with -C CLIENT",
        ));
    }
    Ok((required(first, "client_id")?.to_owned(), "only app"))
}

pub(super) async fn run(a: &Args) -> Result<i32> {
    a.required(1)?;
    let cwd = std::env::current_dir()?;
    let links = a.words[1..]
        .iter()
        .map(|s| Link::argument(s, &cwd))
        .collect::<Result<Vec<_>>>()?;
    // An open request needs an existing interactive connection. Do not
    // start a server for an invalid URL or a stale BROWSER environment.
    let (mut c, _) = server::open(a, &server::selected(a).await?, "cli", false).await?;
    let (client, why) = destination(a, &mut c).await?;
    if a.flag("verbose") {
        eprintln!("rex open: using {} ({why})", output::clean(&client));
    }
    for link in links {
        c.call(
            "client.perform",
            json!({"client_id":client,"action":"client.url.open",
            "args":{"url":link.url()},"origin":"cli"}),
        )
        .await?;
    }
    c.close().await;
    Ok(0)
}

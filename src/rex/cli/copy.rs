use super::{Args, Control, Error, Result, lookup, server};
use crate::rex::{
    copy::{Counts, Destination, FLAVOR, Inputs, Transfer},
    remote::{Data, Endpoint},
    required,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

enum Direction {
    Upload(Inputs, String),
    Download(Vec<String>, PathBuf),
}

fn remote(s: &str) -> Option<(&str, &str)> {
    let (host, path) = s.split_once(':')?;
    if host.contains(['/', '\\'])
        || cfg!(windows) && host.len() == 1 && path.starts_with(['/', '\\'])
    {
        return None;
    }
    Some((host, path))
}

fn parse(a: &mut Args) -> Result<Direction> {
    let (dest, sources) = a.words[1..]
        .split_last()
        .filter(|(_, s)| !s.is_empty())
        .ok_or_else(|| Error::bad("expected cp [-r] SOURCE... DEST"))?;
    let (host, direction) = if let Some((host, path)) = remote(dest) {
        if sources.iter().any(|s| remote(s).is_some()) {
            return Err(Error::bad("only one side can be remote"));
        }
        let paths = sources.iter().map(PathBuf::from).collect::<Vec<_>>();
        let files = Inputs::collect(&paths, a.flag("recursive"), false)?;
        (host, Direction::Upload(files, path.into()))
    } else {
        let mut paths = Vec::new();
        let mut selected = None;
        for s in sources {
            let (host, path) =
                remote(s).ok_or_else(|| Error::bad("expected a remote source or destination"))?;
            if selected.replace(host).is_some_and(|h| h != host) {
                return Err(Error::bad("sources must be on one host"));
            }
            paths.push(path.to_string());
        }
        (
            selected.unwrap(),
            Direction::Download(paths, PathBuf::from(dest)),
        )
    };
    if !host.is_empty() {
        if a.get("server").is_some_and(|s| s != host) {
            return Err(Error::bad("conflicting copy hosts"));
        }
        a.flags.insert("server".into(), vec![host.into()]);
    }
    Ok(direction)
}

pub(super) async fn run(mut a: Args) -> Result<i32> {
    let direction = parse(&mut a)?;
    let (mut c, ep) = server::open(&a, &server::selected(&a).await?, "cli", false).await?;
    let sid = lookup::session(&a, &mut c, None).await?;
    lookup::attach(&mut c, &sid).await?;
    let result = c
        .call(
            "session.new_block",
            json!({"session_id":sid,"flavor":FLAVOR,
        "options":{"working_dir":"~"},"label":"rex cp"}),
        )
        .await?;
    let bid = required(&result, "block_id")?;
    let ids = json!({"session_id":sid,"block_id":bid});
    let result = transfer(&a, &mut c, &ep, &ids, direction).await;
    let close = c.call("block.close", ids).await;
    c.close().await;
    result?;
    close?;
    Ok(0)
}

async fn transfer(
    a: &Args,
    c: &mut Control,
    ep: &Endpoint,
    ids: &Value,
    direction: Direction,
) -> Result<()> {
    let mut p = ids.clone();
    let reference = Uuid::new_v4();
    let (reply, job) = match direction {
        Direction::Upload(inputs, path) => {
            p["method"] = json!("upload_begin");
            p["args"] = json!(inputs.counts);
            p["args"]["ref"] = json!(format!("upload:{reference}"));
            p["args"]["path"] = json!(path);
            let r = c.call("block.method", p).await?;
            (r, Transfer::Send(inputs))
        }
        Direction::Download(paths, path) => {
            p["method"] = json!("download_begin");
            p["args"] = json!({"ref":format!("download:{reference}"),"paths":paths,"recursive":a.flag("recursive")});
            let r = c.call("block.method", p).await?;
            let counts: Counts = serde_json::from_value(r.clone())?;
            let dest = Destination::new(path, counts)?;
            (r, Transfer::Receive(dest))
        }
    };
    Data::copy(
        ep,
        required(&reply, "ticket")?,
        c.timeout,
        job,
        a.flag("progress"),
    )
    .await
}

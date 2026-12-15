use super::{Args, Endpoint, Error, Result, pretty, server};
use crate::rex::hosts::{Profile, Profiles};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
pub(super) mod home;

fn changed(a: &Args, current: &Profile) -> Result<Profile> {
    if ["label", "endpoint", "icon"]
        .iter()
        .all(|k| a.get(k).is_none())
    {
        return Err(Error::bad(
            "expected edit LABEL and --label, --endpoint or --icon",
        ));
    }
    Profile::new(
        a.get("label").unwrap_or(&current.label),
        a.flags.get("endpoint").unwrap_or(&current.endpoints),
        a.get("icon").unwrap_or(&current.icon),
    )
}

pub(super) async fn run(a: &Args) -> Result<i32> {
    if a.rex {
        return home::run(a).await;
    }
    let path = Profiles::path();
    if matches!(a.word(1), "add" | "edit" | "remove") {
        let label = a.required(2)?;
        let list = Profiles::change(&path, |list| match a.word(1) {
            "add" => list.put(
                None,
                Profile::new(label, &a.words[3..], a.get("icon").unwrap_or(""))?,
            ),
            "edit" => list.put(Some(label), changed(a, list.get(label)?)?),
            _ => list.remove(label),
        })?;
        if a.flag("json") {
            pretty(&json!(list))?
        }
        return Ok(0);
    }
    let saved = Profiles::read(&path)?;
    if a.word(1) == "check" {
        let labels = if a.words.len() > 2 {
            a.words[2..].to_vec()
        } else {
            saved.hosts.iter().map(|p| p.label.clone()).collect()
        };
        let mut results = Vec::new();
        let mut failed = false;
        let saved = &saved;
        let mut checks=stream::iter(labels).map(|label|async move {
            let result=match saved.endpoints(&label) {
                Ok(eps)=>probe(a,&eps,&mut Vec::new()).await,
                Err(error)=>Err(error),
            };
            match result {
                Ok((endpoint,status))=>json!({"label":label,"endpoint":endpoint,"host_id":status["host_id"],"ok":true}),
                Err(e)=>json!({"label":label,"ok":false,"error":e.message}),
            }
        }).buffer_unordered(4);
        while let Some(r) = checks.next().await {
            failed |= r["ok"] != true;
            if !a.flag("json") {
                println!(
                    "{}  {}",
                    r["label"].as_str().unwrap_or_default(),
                    r["error"]
                        .as_str()
                        .or_else(|| r["endpoint"].as_str())
                        .unwrap_or_default()
                )
            }
            results.push(r);
        }
        if a.flag("json") {
            pretty(&json!({"hosts":results}))?
        }
        return Ok(i32::from(failed));
    }
    if !matches!(a.word(1), "list" | "ls" | "") {
        return Err(Error::bad(
            "expected hosts list, add, edit, remove or check",
        ));
    }
    if a.flag("json") {
        pretty(&json!(saved))?
    } else {
        for host in &saved.hosts {
            println!("{}  {}", host.label, host.endpoints.join("  "))
        }
    }
    Ok(0)
}

// Bound the complete fallback sequence for each host. Do not report
// endpoints we never reached before the deadline.
async fn probe(a: &Args, eps: &[Endpoint], attempts: &mut Vec<Value>) -> Result<(String, Value)> {
    use tokio::time::{Instant, timeout_at};
    let deadline = Instant::now() + a.timeout()?;
    let mut last = None;
    for ep in eps {
        let result = timeout_at(deadline, async {
            let (mut control, _) = server::open(a, std::slice::from_ref(ep), "cli", false).await?;
            let status = control.call("server.status", json!({})).await;
            control.close().await;
            status
        })
        .await
        .unwrap_or_else(|_| Err(Error::internal("connection timed out")));
        match result {
            Ok(status) => {
                attempts.push(json!({"endpoint":ep.uri()}));
                return Ok((ep.uri(), status));
            }
            Err(e) => {
                attempts.push(json!({"endpoint":ep.uri(),"error":e.message}));
                last = Some(e);
                if Instant::now() >= deadline {
                    break;
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| Error::bad("expected host endpoints")))
}

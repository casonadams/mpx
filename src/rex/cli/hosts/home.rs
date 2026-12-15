//! Rex's per-account host directory lives on the local server. Never
//! follow a selected SSH peer to find it or copy entries into device profiles.
use super::{Args, Endpoint, Error, Profile, Result, changed, pretty, probe, server};
use crate::rex::{
    cli::{
        Control,
        output::{clean, table},
    },
    required,
};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};

struct Home {
    endpoint: Endpoint,
    entries: Vec<Value>,
}

impl Home {
    async fn load(a: &Args) -> Result<(Self, Control)> {
        let mut local = Args::default();
        local.words.push("hosts".into());
        local.flags.insert("server".into(), vec!["Local".into()]);
        for key in ["autostart", "timeout"] {
            if let Some(value) = a.get(key) {
                local.flags.insert(key.into(), vec![value.into()]);
            }
        }
        let endpoint = server::default_endpoint(&crate::ipc::socket_dir());
        let (mut control, _) = server::open(&local, std::slice::from_ref(&endpoint), "cli", true)
            .await
            .map_err(|mut e| {
                e.message = format!("home this machine is unreachable: {}", e.message);
                e
            })?;
        let mut list = control.call("hosts.list", json!({})).await?;
        let entries = match list["hosts"].take() {
            Value::Array(v) => v,
            Value::Null => vec![],
            _ => return Err(Error::bad("invalid host list")),
        };
        Ok((Self { endpoint, entries }, control))
    }

    fn find(&self, label: &str) -> Result<&Value> {
        let name = label.to_lowercase();
        self.entries
            .iter()
            .find(|entry| {
                entry["label"]
                    .as_str()
                    .is_some_and(|l| l.to_lowercase() == name)
            })
            .ok_or_else(|| Error::internal(format!("no host has that label: {label:?}")))
    }

    fn show(&self, a: &Args) -> Result<()> {
        if a.flag("json") {
            let hosts = self
                .entries
                .iter()
                .map(|entry| json!({"host":entry,"from":"home","held":false}))
                .collect::<Vec<_>>();
            return pretty(
                &json!({"home":{"label":"","endpoint":self.endpoint.uri(),"this_machine":true,"reached":true},"hosts":hosts,"warnings":[]}),
            );
        }
        let mut rows = vec![vec!["LABEL".into(), "ENDPOINTS".into(), "SOURCE".into()]];
        for host in &self.entries {
            let entry: Profile = serde_json::from_value(host.clone())?;
            rows.push(vec![
                clean(&entry.label),
                clean(&entry.endpoints.join(", ")),
                clean(host["source"].as_str().unwrap_or("stored")),
            ]);
        }
        print!("{}", table(rows));
        Ok(())
    }

    async fn change(&self, a: &Args, c: &mut Control) -> Result<()> {
        let label = a.required(2)?;
        let (verb, item) = match a.word(1) {
            "add" => {
                if self.find(label).is_ok() {
                    return Err(Error::internal(format!("host {label:?} already exists")));
                }
                let profile = Profile::new(label, &a.words[3..], a.get("icon").unwrap_or(""))?;
                ("Added", json!(profile))
            }
            "edit" => {
                let mut item = self.find(label)?.clone();
                let entry = changed(a, &serde_json::from_value(item.clone())?)?;
                item["label"] = json!(entry.label);
                item["endpoints"] = json!(entry.endpoints);
                if entry.icon.is_empty() {
                    item.as_object_mut().unwrap().remove("icon");
                } else {
                    item["icon"] = json!(entry.icon);
                }
                ("Changed", item)
            }
            _ => {
                let before = self.find(label)?;
                let id = required(before, "id")?;
                let result = c.call("hosts.remove", json!({"id":id})).await?;
                if result["removed"] != true {
                    return Err(Error::missing("host was already removed"));
                }
                if a.flag("json") {
                    return pretty(&result);
                }
                println!("Removed {}.", clean(required(before, "label")?));
                return Ok(());
            }
        };
        let result = c.call("hosts.put", json!({"host":item})).await?;
        if a.flag("json") {
            return pretty(&result);
        }
        println!("{verb} {}.", clean(required(&result["host"], "label")?));
        Ok(())
    }
}

fn endpoints(entry: &Value) -> Result<Vec<Endpoint>> {
    // Validate addresses only on explicit lookup. Listing unknown
    // transport types is harmless. An unknown scheme is never dialled.
    let profile: Profile = serde_json::from_value(entry.clone())?;
    if profile.endpoints.is_empty() || profile.endpoints.len() > 32 {
        return Err(Error::bad("expected host endpoints"));
    }
    profile
        .endpoints
        .iter()
        .map(|address| Endpoint::parse(address))
        .collect()
}

pub(in crate::rex::cli) async fn resolve(a: &Args, label: &str) -> Result<Vec<Endpoint>> {
    let (home, mut c) = Home::load(a).await?;
    c.close().await;
    endpoints(home.find(label)?)
}

pub(super) async fn run(a: &Args) -> Result<i32> {
    let (home, mut c) = Home::load(a).await?;
    if a.word(1) == "check" {
        c.close().await;
        check(a, &home).await?;
    } else {
        let result = match a.word(1) {
            "add" | "edit" | "remove" => home.change(a, &mut c).await,
            _ => home.show(a),
        };
        c.close().await;
        result?;
    }
    Ok(0)
}

async fn report(a: &Args, item: &Value) -> Value {
    let mut attempts = Vec::new();
    let result = match endpoints(item) {
        Ok(eps) => probe(a, &eps, &mut attempts).await,
        Err(error) => Err(error),
    };
    let mut row = match result {
        Ok((ep, _)) => json!({"status":"reachable","endpoint":ep}),
        Err(error) => {
            let detail = clean(&error.message);
            let status = if detail.contains("handshake") || detail.contains("API revision") {
                "down"
            } else {
                "unreachable_from_here"
            };
            json!({"status":status,"detail":detail})
        }
    };
    row["attempts"] = Value::Array(attempts);
    row["label"] = item["label"].clone();
    row["id"] = item["id"].clone();
    row
}

async fn check(a: &Args, home: &Home) -> Result<()> {
    let selected = if a.words.len() > 2 {
        a.words[2..]
            .iter()
            .map(|name| home.find(name))
            .collect::<Result<Vec<_>>>()?
    } else {
        home.entries.iter().collect()
    };
    let mut checks = stream::iter(selected)
        .map(|item| report(a, item))
        .buffered(4);
    let mut hosts = Vec::new();
    while let Some(r) = checks.next().await {
        hosts.push(r);
    }
    if a.flag("json") {
        return pretty(&json!({"hosts":hosts}));
    }
    let mut rows = vec![vec![
        "LABEL".into(),
        "STATUS".into(),
        "ENDPOINT".into(),
        "DETAIL".into(),
    ]];
    for host in hosts {
        let field = |key: &str| clean(host[key].as_str().unwrap_or_default());
        let status = match field("status").as_str() {
            "unreachable_from_here" => "not reachable from here".into(),
            name => name.into(),
        };
        rows.push(vec![
            field("label"),
            status,
            field("endpoint"),
            field("detail"),
        ]);
    }
    print!("{}", table(rows));
    Ok(())
}

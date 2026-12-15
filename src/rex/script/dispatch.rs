use super::{Error, Result, Scripts, Step, load_config};
use crate::rex::{bindings, host::Host, peers::Connection, required};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::sync::Arc;

fn offered(ctx: &mut Value) -> Result<IndexMap<String, String>> {
    let mut routes = IndexMap::new();
    if !ctx["servers"].is_null() {
        let servers = ctx["servers"]
            .as_array()
            .filter(|v| v.len() <= 256)
            .ok_or_else(|| Error::bad("expected servers"))?;
        for entry in servers {
            let name = required(entry, "name")?;
            let id = required(entry, "id")?;
            if name.len() > 256 || id.len() > 1024 || routes.contains_key(name) {
                return Err(Error::bad("invalid or duplicate server name"));
            }
            routes.insert(name.to_owned(), id.to_owned());
        }
    }
    if !ctx["server"].is_null() {
        if !routes.contains_key(required(ctx, "server")?) {
            return Err(Error::bad("server was not offered by this client"));
        }
        for (key, kind) in [("session_id", "session:"), ("block_id", "block:")] {
            if !ctx[key].is_null()
                && !required(ctx, key)?
                    .strip_prefix(kind)
                    .is_some_and(|s| uuid::Uuid::try_parse(s).is_ok())
            {
                return Err(Error::bad(format!("invalid {key}")));
            }
        }
    }
    ctx["servers"] = json!(routes.keys().collect::<Vec<_>>());
    Ok(routes)
}

impl Host {
    pub async fn keymap(&self, c: &Connection, p: &Value) -> Result<Value> {
        let config = self.scripts.read().await.clone();
        let scripts = self.clients.lock().await.find(&c.id)?.scripts.clone();
        let mut result = bindings::for_host(p, &config.layer, &scripts.layer, !self.opts.no_fs)?;
        result["config"]["instance_id"] = json!(self.instance);
        if let Some(peer) = self.clients.lock().await.peers.get_mut(&c.id) {
            peer.actions = p.get("actions").cloned().unwrap_or_else(|| json!([]));
        }
        Ok(result)
    }

    pub async fn set_script(&self, c: &Connection, p: &Value) -> Result<Value> {
        let scripts = Scripts::load(p)?;
        let reply = json!({"bindings":scripts.keys(),"diagnostics":scripts.layer.get("diagnostics").cloned().unwrap_or_else(||json!([]))});
        self.clients
            .lock()
            .await
            .peers
            .get_mut(&c.id)
            .ok_or_else(|| Error::missing("client disconnected"))?
            .scripts = Arc::new(scripts);
        Ok(reply)
    }

    pub async fn reload_scripts(&self) -> Result<Value> {
        let mut current = self.scripts.write().await;
        let generation = current.layer["config"]["generation"].as_u64().unwrap_or(0);
        match load_config(self.opts.script_path.as_deref(), generation + 1) {
            Ok(next) => {
                let reply = json!({"generation":generation+1,"diagnostics":next.layer.get("diagnostics").cloned().unwrap_or_else(||json!([]))});
                let config = next.layer["config"].clone();
                self.reload_directory(&current.layer, &next.layer).await;
                self.rules.send_replace(next.rules.clone());
                *current = Arc::new(next);
                self.emit("", "keymap_changed", config);
                Ok(reply)
            }
            Err(e) => Ok(
                json!({"generation":generation,"diagnostics":[super::config::diagnostic(self.opts.script_path.as_deref(), &e.message)]}),
            ),
        }
    }

    async fn invoke(
        self: &Arc<Self>,
        c: &mut Connection,
        scripts: &Scripts,
        which: &str,
        mut p: Value,
    ) -> Result<Value> {
        let action = p["action"].as_str().unwrap_or_default().to_owned();
        let routes = if which == "action" {
            offered(&mut p)?
        } else {
            p["server"] = Value::Null;
            p["servers"] = Value::Null;
            IndexMap::new()
        };
        let mut job = scripts.invocation(which, p)?;
        let mut result = Ok(Value::Null);
        for _ in 0..256 {
            let req = match job
                .advance(result)
                .map_err(|e| Error::internal(e.message))?
            {
                Step::Done(value) => return Ok(value),
                Step::Request(req) if req["op"] == "prompt" && which == "action" => {
                    result = self.prompt(&action, &req).await;
                    continue;
                }
                Step::Request(req) if req["op"] == "call" => req,
                _ => return Err(Error::bad("only server API calls are available in actions")),
            };
            let method = required(&req, "method")?;
            if !req["server"].is_null() {
                let label = required(&req, "server")?;
                let target = routes
                    .get(label)
                    .ok_or_else(|| Error::bad("server not offered for this action"))?;
                result = self.relay(&c.id, target, method, &req["payload"]).await;
                continue;
            }
            // Keep nested actions in this Lua VM. Reentering via RPC
            // could wait on the same callback or change its script set.
            result = if matches!(
                method,
                "client.action"
                    | "client.key"
                    | "client.set_script"
                    | "client.reply"
                    | "client.perform"
                    | "server.stop"
                    | "server.config_reload"
            ) {
                Err(Error::bad("method unavailable inside an action"))
            } else {
                Box::pin(self.call(c, method, &req["payload"])).await
            };
        }
        Err(Error::bad("action made too many server calls"))
    }

    pub async fn run_action(self: &Arc<Self>, c: &mut Connection, p: &Value) -> Result<Value> {
        let name = required(p, "action")?;
        let scripts = self.scripts.read().await.clone();
        if !scripts.contains(name) {
            return Err(Error::missing("unknown server action"));
        }
        if !p["args"].is_null() && !p["args"].is_object() {
            return Err(Error::bad("expected action arguments"));
        }
        let mut ctx = p.clone();
        ctx["client_id"] = json!(c.id);
        ctx["origin"] = match p["origin"].as_str() {
            Some("script") => return Err(Error::bad("reserved action origin")),
            Some(origin @ ("palette" | "key")) => json!(origin),
            _ => json!("api"),
        };
        if !p["block_id"].is_null() && !p["session_id"].is_string() {
            return Err(Error::bad("a block requires a session"));
        }
        if p["server"].is_null()
            && let Some(sid) = p["session_id"].as_str()
        {
            let shared = self.attached(c, sid).await?;
            let s = shared.lock().await;
            if let Some(id) = p["block_id"].as_str() {
                s.block(id)?;
            } else if let Ok(b) = s.active_block() {
                ctx["block_id"] = json!(b.id)
            }
        }
        self.invoke(c, &scripts, "action", ctx).await
    }

    pub async fn run_key(self: &Arc<Self>, c: &mut Connection, p: &Value) -> Result<Value> {
        let sid = required(p, "session_id")?;
        let shared = self.attached(c, sid).await?;
        let mut ctx = p.clone();
        {
            let s = shared.lock().await;
            if let Some(id) = p["block_id"].as_str() {
                s.block(id)?;
            } else if let Ok(b) = s.active_block() {
                ctx["block_id"] = json!(b.id)
            }
        }
        if !matches!(p["key"]["action"].as_str(), Some("release")) {
            let client = self.clients.lock().await.find(&c.id)?.scripts.clone();
            let config = self.scripts.read().await.clone();
            if client.machine.is_some() || config.machine.is_some() {
                let seq = sequence(p)?;
                ctx["sequence"] = json!(seq);
                ctx["client_id"] = json!(c.id);
                ctx["origin"] = json!("key");
                for scripts in [client, config] {
                    if scripts.keys().contains(&seq) {
                        let answer = self.invoke(c, &scripts, "key", ctx.clone()).await?;
                        if answer["handled"] == true {
                            return Ok(answer);
                        }
                    }
                }
            }
        }
        if ctx["block_id"].is_null() {
            return Ok(json!({"handled":false}));
        }
        let mut s = shared.lock().await;
        self.terminal(c, &mut s, "client.key", &ctx).await
    }
}

fn sequence(p: &Value) -> Result<String> {
    let mut keys = Vec::new();
    for k in p["prefix"]
        .as_array()
        .into_iter()
        .flatten()
        .chain([&p["key"]])
    {
        if let Some(name) = k.as_str() {
            keys.push(bindings::canonical(name));
            continue;
        }
        let key = required(k, "key")?;
        let key = key
            .strip_prefix("key_")
            .or_else(|| key.strip_prefix("digit_"))
            .or_else(|| key.strip_prefix("arrow_"))
            .unwrap_or(key);
        let mods = k["mods"].as_str().unwrap_or("");
        let name = if mods.is_empty() {
            key.to_string()
        } else {
            format!("{mods}+{key}")
        };
        keys.push(bindings::canonical(&name));
    }
    Ok(keys.join(">"))
}

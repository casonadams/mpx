//! Drive user-supplied scripts on the CLI side of a connection. This is
//! the only script host with access to the local command runner.
use super::{Args, Control, Error, Result};
use crate::rex::{
    MAX_MESSAGE, required,
    script::{Job, Machine, Step},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};

pub(super) async fn run(
    a: &Args,
    c: &mut Control,
    name: &str,
    source: &str,
    context: &Value,
) -> Result<(Value, i32)> {
    if a.flag("all") {
        c.call("session.attach_all", json!({"event_scope":"all"}))
            .await?;
    }
    let machine = if name == "-" || a.get("eval").is_some() {
        Machine::new(context, true)?
    } else {
        Machine::from_file(context, true, std::path::Path::new(name), source.len())?
    };
    let mut driver = Driver {
        c,
        context,
        timers: Default::default(),
        code: None,
    };
    let mut value = driver.drive(machine.start(name, source)?).await?;
    if let Some(action) = a.get("action")
        && driver.code.is_none()
    {
        let mut p = context.clone();
        p["action"] = json!(action);
        value = driver.drive(machine.callback("action", p)?).await?["result"].take();
    }
    if driver.code.is_none() {
        let watching = machine.callback("watching", Value::Null)?.evaluate()? == true;
        let events = driver.events(&machine, watching, a.flag("fail-fast"));
        if let Some(limit) = a.get("for") {
            if let Ok(result) = timeout(Args::duration(limit)?, events).await {
                result?
            }
        } else {
            events.await?
        }
    }
    Ok((value, driver.code.unwrap_or(0)))
}

struct Driver<'a> {
    c: &'a mut Control,
    context: &'a Value,
    timers: BTreeMap<u64, (Instant, Option<Duration>)>,
    code: Option<i32>,
}

impl Driver<'_> {
    async fn drive(&mut self, mut job: Job) -> Result<Value> {
        let mut reply = Ok(Value::Null);
        loop {
            let p = match job.advance(reply)? {
                Step::Done(value) => return Ok(value),
                Step::Request(p) => p,
            };
            reply = match required(&p, "op")? {
                "call" => {
                    self.c
                        .call(required(&p, "method")?, p["payload"].clone())
                        .await
                }
                "stop" => {
                    self.code = Some(
                        p["code"]
                            .as_u64()
                            .and_then(|n| u8::try_from(n).ok())
                            .ok_or_else(|| Error::bad("invalid exit code"))?
                            as i32,
                    );
                    return Ok(Value::Null);
                }
                "sleep" => {
                    sleep(interval(&p["seconds"])?).await;
                    Ok(Value::Null)
                }
                "timer" => {
                    if self.timers.len() >= 1024 {
                        return Err(Error::bad("timer limit exceeded"));
                    }
                    let d = interval(&p["seconds"])?;
                    self.timers.insert(
                        p["id"].as_u64().unwrap_or(0),
                        (Instant::now() + d, (p["recurring"] == true).then_some(d)),
                    );
                    Ok(Value::Null)
                }
                "cancel" => {
                    self.timers.remove(&p["id"].as_u64().unwrap_or(0));
                    Ok(Value::Null)
                }
                "wait" => self.wait(&p).await,
                "exec" => execute(&p).await,
                _ => return Err(Error::bad("unknown script operation")),
            };
        }
    }

    fn event(&self, v: &Value) -> Value {
        crate::rex::script::message(self.context, v)
    }

    async fn wait(&mut self, p: &Value) -> Result<Value> {
        let event = required(p, "event")?;
        let expires = if p["seconds"].is_null() {
            None
        } else {
            Some(Instant::now() + interval(&p["seconds"])?)
        };
        loop {
            let next = if let Some(at) = expires {
                timeout_at(at, self.c.next_event())
                    .await
                    .map_err(|_| Error::bad("timeout"))??
            } else {
                self.c.next_event().await?
            };
            let message = self.event(&next);
            if (message["name"] == event || message["event"]["type"] == event)
                && p["filter"]
                    .as_object()
                    .is_none_or(|fields| fields.iter().all(|(k, v)| message["event"][k] == *v))
            {
                return Ok(message);
            }
        }
    }

    async fn events(&mut self, machine: &Machine, watch: bool, fail_fast: bool) -> Result<()> {
        while self.code.is_none() && (watch || !self.timers.is_empty()) {
            let soon = self
                .timers
                .iter()
                .min_by_key(|(_, v)| v.0)
                .map(|(&id, &v)| (id, v));
            let msg = tokio::select! {
                event=self.c.next_event()=>self.event(&event?),
                _=async{if let Some((_,(at,_)))=soon{sleep_until(at).await}},if soon.is_some()=>{
                    let (id,(_,again))=soon.unwrap();
                    self.timers.remove(&id);
                    if let Some(d)=again{self.timers.insert(id,(Instant::now()+d,again));}
                    json!({"context":self.context,"timer":id,"recurring":again.is_some()})
                }
            };
            if let Err(e) = self.drive(machine.callback("event", msg)?).await {
                if fail_fast {
                    return Err(e);
                }
                eprintln!("{e}")
            }
        }
        Ok(())
    }
}

fn interval(seconds: &Value) -> Result<Duration> {
    seconds
        .as_f64()
        .filter(|s| *s >= 0.0 && *s <= 31_536_000.)
        .and_then(|n| Duration::try_from_secs_f64(n).ok())
        .ok_or_else(|| Error::bad("invalid duration"))
}

async fn drain(input: impl tokio::io::AsyncRead + Unpin) -> Result<String> {
    let mut bytes = Vec::new();
    input
        .take((MAX_MESSAGE + 1) as u64)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > MAX_MESSAGE {
        return Err(Error::bad("command output limit exceeded"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn execute(p: &Value) -> Result<Value> {
    let argv: Vec<String> = serde_json::from_value(p["argv"].clone())?;
    let mut cmd = Command::new(argv.first().ok_or_else(|| Error::bad("missing program"))?);
    cmd.args(&argv[1..])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let opts = &p["options"];
    if let Some(cwd) = opts["cwd"].as_str() {
        cmd.current_dir(cwd);
    }
    if let Some(env) = opts["env"].as_object() {
        for (key, v) in env {
            cmd.env(
                key,
                v.as_str()
                    .ok_or_else(|| Error::bad("environment values must be strings"))?,
            );
        }
    }
    let limit = if opts["timeout"].is_null() {
        Duration::from_secs(60)
    } else {
        interval(&opts["timeout"])?
    };
    let mut child = cmd.spawn()?;
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    timeout(limit,async{
        let (status,stdout,stderr)=tokio::try_join!(async{Ok::<_,Error>(child.wait().await?)},drain(out),drain(err))?;
        Ok(json!({"ok":status.success(),"code":status.code(),"stdout":stdout,"stderr":stderr,"output":format!("{stdout}{stderr}")}))
    }).await.map_err(|_|Error::bad("command timed out"))?
}

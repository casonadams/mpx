//! A Rex block keeps its identity, working directory and explicit launch
//! environment across a restart. Replaying the original command can repeat a
//! one-off operation. Prepare a fresh shell before saving and again when
//! loading, since earlier snapshots can still contain the original argv.
mod live;
mod permit;
mod plan;
mod rule;
mod settings;
pub use permit::Saved;
pub use plan::Plan;
pub use rule::Rule;
pub(crate) use settings::configure;

use crate::{
    client::Client,
    protocol::{NodeInfo, NodeRequest, Request, Response, TerminalOp},
    store::{RestorePlan, SessionSnapshot, SnapshotStore},
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::watch;

pub(crate) struct Restore {
    pub rules: watch::Receiver<Arc<[Rule]>>,
    pub search: Arc<[PathBuf]>,
    pub shell: String,
    pub home: PathBuf,
    pub endpoint: String,
}

impl Restore {
    pub fn shells(&self, snapshot: &mut SessionSnapshot, loading: bool) {
        for pane in snapshot.windows.iter_mut().flat_map(|w| &mut w.panes) {
            if !pane.pty || pane.startup.as_deref().is_some_and(|s| s.display.is_some()) {
                continue;
            }
            pane.command.clone_from(&self.shell);
            pane.args.clear();
            if !cfg!(windows) {
                pane.args.push("-l".into());
            }
            pane.resume_rule = None;
            pane.session_id = None;
            for (key, value) in &mut pane.env {
                match key.as_str() {
                    "SHELL" => value.clone_from(&self.shell),
                    "REX_SERVER" | "MPX_REX_SERVER" => value.clone_from(&self.endpoint),
                    _ => (),
                }
            }
            if loading
                && pane
                    .cwd
                    .as_deref()
                    .is_none_or(|cwd| !Path::new(cwd).is_dir())
            {
                pane.cwd = self
                    .home
                    .is_dir()
                    .then(|| self.home.to_string_lossy().into_owned());
            }
        }
    }
}

impl Restore {
    pub async fn capture(
        &self,
        snapshot: &mut SessionSnapshot,
        mut facts: HashMap<String, (NodeInfo, Value)>,
    ) {
        let rules = self.rules.borrow().clone();
        let detect = rules.iter().any(|r| r.detect);
        let requests = snapshot
            .windows
            .iter()
            .flat_map(|w| &w.panes)
            .filter_map(|pane| {
                let (info, records) = facts.remove(&pane.name)?;
                if !detect && records["records"].as_array().is_none_or(Vec::is_empty) {
                    return None;
                }
                let search = permit::paths(pane, &self.search);
                Some((pane.name.clone(), info, records, search))
            })
            .collect::<Vec<_>>();
        if requests.is_empty() {
            return;
        }
        let home = self.home.clone();
        let Ok(mut saved) = tokio::task::spawn_blocking(move || {
            requests
                .into_iter()
                .filter_map(|(name, info, mut records, search)| {
                    let program = permit::inspect(&rules, &home, &search, &info, &mut records)?;
                    Some((name, Box::new(program)))
                })
                .collect::<HashMap<_, _>>()
        })
        .await
        else {
            return;
        };
        for pane in snapshot.windows.iter_mut().flat_map(|w| &mut w.panes) {
            pane.program = saved.remove(&pane.name);
        }
    }

    pub async fn consume(
        &self,
        mut snapshot: SessionSnapshot,
        store: &SnapshotStore,
        plan: &mut RestorePlan,
    ) {
        let saved = snapshot
            .windows
            .iter_mut()
            .flat_map(|w| &mut w.panes)
            .filter_map(|p| Some((p.name.clone(), p.program.take()?)))
            .collect::<HashMap<_, _>>();
        if saved.is_empty() {
            return;
        }
        // Avoid crash loops. Even a program that fails at launch is attempted
        // at most once until the live pane supplies fresh evidence.
        let store = store.clone();
        if !matches!(
            tokio::task::spawn_blocking(move || store.save(&snapshot)).await,
            Ok(Ok(()))
        ) {
            return;
        }
        let rules = self.rules.borrow().clone();
        for cmd in plan.windows.iter_mut().flat_map(|w| &mut w.panes) {
            if let Some(saved) = saved.get(&cmd.name) {
                saved.restart(&rules, &self.home, cmd);
            }
        }
    }
}

impl super::host::Host {
    pub(super) async fn program_records(
        &self,
        client: &mut Client,
        name: String,
    ) -> super::Result<Value> {
        let info = client.status(&name).await?;
        let mut records = match client
            .call(Request::Node(NodeRequest::Terminal {
                name,
                op: TerminalOp::ProgramResume,
            }))
            .await?
        {
            Response::TerminalReport(Some(v)) => v,
            Response::Error(e) => return Err(super::Error::bad(e)),
            _ => return Err(super::Error::internal("missing program records")),
        };
        let rules = self.rules.borrow().clone();
        if rules.is_empty() && self.scripts.read().await.layer["settings_incomplete"] == true {
            for record in records["records"].as_array_mut().into_iter().flatten() {
                record["untrusted_reason"] = Value::from("config_incomplete")
            }
            return Ok(records);
        }
        let search = self.opts.search.clone();
        let home = self.opts.home.clone();
        tokio::task::spawn_blocking(move || {
            permit::inspect(&rules, &home, &search, &info, &mut records);
            records
        })
        .await
        .map_err(|e| super::Error::internal(e.to_string()))
    }

    /// Use the same decision for subscribed clients. Only promote named
    /// public fields from the corresponding report. It may have been
    /// replaced or withdrawn while this event waited in the mailbox.
    pub(super) async fn resume_change(
        &self,
        client: &mut Client,
        target: String,
        mut event: Value,
    ) -> Value {
        if let Some(reports) = event["records"].as_array_mut().filter(|r| !r.is_empty())
            && let Ok(records) = self.program_records(client, target).await
            && let Some(current) = records["records"].as_array()
        {
            for r in reports {
                if let Some(now) = current.iter().find(|n| {
                    ["owner", "reported_at", "program"]
                        .iter()
                        .all(|k| n[k] == r[k])
                        && n["source"].is_null()
                }) {
                    for key in [
                        "chosen",
                        "trusted",
                        "untrusted_reason",
                        "rule",
                        "cwd",
                        "program_path",
                    ] {
                        if let Some(value) = now.get(key) {
                            r[key] = value.clone();
                        } else if let Some(object) = r.as_object_mut() {
                            object.remove(key);
                        }
                    }
                }
            }
        }
        event
    }
}

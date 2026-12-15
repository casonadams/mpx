//! Saving the session snapshot: when a save is due, what a snapshot records for each pane, and
//! which resume rule and session id a pane's process carries.

use std::time::Duration;

use futures_util::future::join_all;
use tokio::time::Instant;
use tracing::warn;

use super::Session;
use crate::config::ResumeRule;
use crate::daemon::snapshot::{PaneRecord, build_snapshot};
use crate::node::now_ms;
use crate::protocol::NodeInfo;
use crate::store::SessionSnapshot;

/// How long a change waits before the snapshot is written, so a burst of changes saves once.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

impl Session {
    /// The resume rule and session id of each pane, from its program name and facts. Reading the
    /// program's own files blocks, so it runs on the blocking pool; a lookup that fails leaves its
    /// pane without a resume rule.
    async fn resolve_resumes(
        &self,
        lookups: Vec<(String, Option<NodeInfo>)>,
    ) -> Vec<(Option<String>, Option<String>)> {
        let count = lookups.len();
        let rules = self.config.resume.clone();
        let home = crate::config::home_dir();
        let resolved = tokio::task::spawn_blocking(move || {
            lookups
                .iter()
                .map(|(name, info)| resolve_resume(name, &rules, info.as_ref(), home.as_deref()))
                .collect::<Vec<_>>()
        })
        .await;
        resolved.unwrap_or_else(|e| {
            warn!("could not look up resume rules: {e}");
            vec![(None, None); count]
        })
    }

    pub(super) fn schedule_save(&mut self) {
        if self.durable && !self.shutting_down && self.save_due.is_none() {
            self.save_due = Some(Instant::now() + SAVE_DEBOUNCE);
        }
    }

    /// Queues the snapshot to be written, then the scrollback its panes have to restore. An unclean save is
    /// dropped once shutdown has begun.
    pub(super) async fn save(&mut self, clean: bool) {
        if !self.durable || (self.shutting_down && !clean) {
            return;
        }
        let snapshot = self.snapshot(clean).await;
        let panes = snapshot
            .windows
            .iter()
            .flat_map(|window| window.panes.iter().map(|pane| pane.name.clone()))
            .collect();
        self.scrollback.save_snapshot(snapshot);
        self.flush_scrollback(clean).await;
        self.retain_scrollback(panes);
    }

    async fn snapshot(&self, clean: bool) -> SessionSnapshot {
        let panes: Vec<(String, &super::Entry)> = self
            .workspace
            .windows
            .iter()
            .flat_map(|window| window.leaves())
            .filter_map(|leaf| self.nodes.get(&leaf).map(|entry| (leaf, entry)))
            .collect();
        let infos: Vec<Option<NodeInfo>> =
            join_all(panes.iter().map(|(_, entry)| entry.handle.info(true)))
                .await
                .into_iter()
                .map(Result::ok)
                .collect();
        let mut facts = std::collections::HashMap::new();
        if let Some(restore) = &self.shared_restore
            && !restore.rules.borrow().is_empty()
        {
            let detect = restore.rules.borrow().iter().any(|r| r.detect);
            let probes = panes
                .iter()
                .zip(&infos)
                .filter_map(|((name, entry), info)| {
                    if !entry.resume_reported && !detect {
                        return None;
                    }
                    let info = info.as_ref().filter(|i| i.pty && i.pid.is_some())?;
                    Some(async move {
                        if !entry.resume_reported {
                            return Some((
                                name.clone(),
                                (info.clone(), serde_json::json!({"records":[]})),
                            ));
                        }
                        let reply = entry
                            .handle
                            .terminal(crate::protocol::TerminalOp::ProgramResume)
                            .await;
                        if let crate::protocol::Response::TerminalReport(Some(v)) = reply {
                            return Some((name.clone(), (info.clone(), v)));
                        }
                        None
                    })
                });
            facts.extend(join_all(probes).await.into_iter().flatten());
        }
        let resumes = if self.shared_restore.is_some() || self.config.resume.is_empty() {
            vec![(None, None); panes.len()]
        } else {
            let lookups = panes
                .iter()
                .zip(&infos)
                .map(|((_, entry), info)| {
                    let foreground = info.as_ref().and_then(|i| i.foreground.clone());
                    (
                        foreground.unwrap_or_else(|| entry.opts.command.clone()),
                        info.clone(),
                    )
                })
                .collect();
            self.resolve_resumes(lookups).await
        };
        let records: Vec<PaneRecord> = panes
            .into_iter()
            .zip(infos)
            .zip(resumes)
            .map(
                |(((leaf, entry), info), (resume_rule, session_id))| PaneRecord {
                    name: leaf,
                    opts: entry.opts.clone(),
                    running: !entry.exited,
                    cwd: info.and_then(|i| i.cwd),
                    resume_rule,
                    session_id,
                },
            )
            .collect();
        let mut snapshot =
            build_snapshot(&self.session, now_ms(), clean, &self.workspace, &records);
        if let Some(policy) = &self.shared_restore {
            policy.shells(&mut snapshot, false);
            policy.capture(&mut snapshot, facts).await;
        }
        snapshot.environment = self.stores.environment();
        snapshot
    }
}

/// The first resume rule that names the program, with the session id it resumes: read from the
/// program's own files, else from the rule's environment variable.
fn resolve_resume(
    lookup_name: &str,
    rules: &[ResumeRule],
    info: Option<&NodeInfo>,
    home: Option<&std::path::Path>,
) -> (Option<String>, Option<String>) {
    for rule in rules {
        let matches = rule.name.eq_ignore_ascii_case(lookup_name)
            || rule
                .detect
                .iter()
                .any(|d| d.eq_ignore_ascii_case(lookup_name));
        if matches {
            let from_files = rule.id_source.zip(home).and_then(|(source, home)| {
                let pid = info.and_then(|i| i.foreground_pid);
                let tty = info.and_then(|i| i.tty.as_deref());
                crate::store::lookup_session_id(source, home, pid, tty)
            });
            let session_id =
                from_files.or_else(|| rule.env_id.as_ref().and_then(|v| std::env::var(v).ok()));
            return (Some(rule.name.clone()), session_id);
        }
    }
    (None, None)
}

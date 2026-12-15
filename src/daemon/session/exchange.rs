//! Moving a PTY changes its session mailbox, never its child, screen or
//! ring buffer. Only co-located daemons exchange handles. A destination
//! validates the entire layout before the source removes anything.
use super::{Entry, Reply, Session, SessionMsg, layout_edit};
use crate::daemon::DaemonState;
use crate::layout::{LayoutNode, Window};
use crate::node::pane::PaneCtx;
use crate::protocol::{LayoutPlacement, PaneId, SessionTree, StreamEvent};
use std::collections::HashSet;
use std::sync::Arc;

type Result<T> = std::result::Result<T, String>;
type Selection = Vec<(String, PaneId)>;

/// Running panes retained for a short undo interval. When the interval
/// expires or the owner leaves, no session holds a handle to kill them.
pub(crate) struct Parked {
    panes: Vec<Entry>,
    stop_on_drop: bool,
}

impl Drop for Parked {
    fn drop(&mut self) {
        if self.stop_on_drop {
            for e in &self.panes {
                drop(e.handle.request_kill());
            }
        }
    }
}

/// Either put one pane back next to its former sibling, or insert
/// independent window trees before a stable destination link id.
pub(crate) enum Landing {
    Split(LayoutPlacement),
    Windows {
        windows: Vec<Window>,
        before: Option<usize>,
        focus: Option<String>,
    },
}

pub(in crate::daemon) enum Exchange {
    Park(Selection, Reply<Result<(SessionTree, Parked)>>),
    Transfer {
        selection: Selection,
        destination: Arc<DaemonState>,
        place: Landing,
        reply: Reply<Result<(SessionTree, SessionTree)>>,
    },
    Receive(Parked, Landing, Reply<Result<SessionTree>>),
}

impl DaemonState {
    async fn exchange<T>(&self, op: impl FnOnce(Reply<Result<T>>) -> Exchange) -> Result<T> {
        self.ask(|reply| SessionMsg::Exchange(Box::new(op(reply))))
            .await?
    }

    pub(crate) async fn park(&self, selection: Selection) -> Result<(SessionTree, Parked)> {
        self.exchange(|reply| Exchange::Park(selection, reply))
            .await
    }

    pub(crate) async fn receive(&self, panes: Parked, place: Landing) -> Result<SessionTree> {
        self.exchange(|reply| Exchange::Receive(panes, place, reply))
            .await
    }

    /// Called under the server's creation lock. This orders any two moves
    /// and ensures that two sessions can never be waiting on one another.
    pub(crate) async fn transfer(
        &self,
        selection: Selection,
        destination: Arc<Self>,
        place: Landing,
    ) -> Result<(SessionTree, SessionTree)> {
        if self.tx.same_channel(&destination.tx) {
            return Err("a transfer requires two sessions".into());
        }
        self.exchange(|reply| Exchange::Transfer {
            selection,
            destination,
            place,
            reply,
        })
        .await
    }
}

impl Session {
    pub(super) async fn exchange(&mut self, op: Exchange) {
        match op {
            Exchange::Park(selection, reply) => {
                let parked = self.selected(&selection).map(|mut batch| {
                    batch.stop_on_drop = true;
                    for e in &mut batch.panes {
                        e.handle.move_to(
                            e.handle.id(),
                            PaneCtx {
                                notify: Arc::new(|_| {}),
                                relay: Arc::default(),
                                pacing: Arc::default(),
                            },
                        );
                    }
                    (self.depart(&selection), batch)
                });
                let _ = reply.send(parked);
            }
            Exchange::Transfer {
                selection,
                destination,
                place,
                reply,
            } => {
                let result = match self.selected(&selection) {
                    Err(e) => Err(e),
                    Ok(batch) => destination
                        .receive(batch, place)
                        .await
                        .map(|tree| (self.depart(&selection), tree)),
                };
                let _ = reply.send(result);
            }
            Exchange::Receive(batch, place, reply) => {
                let _ = reply.send(self.arrive(batch, place));
            }
        }
    }

    fn selected(&self, selection: &Selection) -> Result<Parked> {
        if self.shutting_down || selection.is_empty() {
            return Err("session unavailable".into());
        }
        let mut panes = Vec::new();
        for (name, id) in selection {
            let entry = self
                .nodes
                .get(name)
                .filter(|e| e.handle.id() == *id)
                .ok_or("source pane changed")?;
            if self
                .workspace
                .linked()
                .filter(|(_, w)| w.contains(name))
                .count()
                != 1
            {
                return Err("moving a pane requires a single window link".into());
            }
            panes.push(entry.clone());
        }
        Ok(Parked {
            panes,
            stop_on_drop: false,
        })
    }

    fn depart(&mut self, selection: &Selection) -> SessionTree {
        for (name, _) in selection {
            self.nodes.remove(name);
            self.workspace.remove(name);
        }
        self.moved()
    }

    fn arrive(&mut self, mut batch: Parked, place: Landing) -> Result<SessionTree> {
        if self.shutting_down {
            return Err("session shutting down".into());
        }
        let mut next = self.workspace.clone();
        let mut names = HashSet::new();
        for e in &batch.panes {
            let name = e.handle.name();
            self.check_name(name)?;
            names.insert(name.to_owned());
        }
        match place {
            Landing::Split(place) => {
                let name = batch.panes[0].handle.name();
                if names.len() != 1
                    || !names.remove(name)
                    || !matches!(place, LayoutPlacement::Split { .. })
                {
                    return Err("invalid restored split".into());
                }
                layout_edit::place(&mut next, LayoutNode::leaf(name.to_owned()), place, true)?;
            }
            Landing::Windows {
                windows,
                before,
                focus,
            } => {
                for mut window in windows {
                    let leaves = window.leaves();
                    if leaves.is_empty() || !leaves.iter().all(|n| names.remove(n)) {
                        return Err("source window changed".into());
                    }
                    let link = next.next_link_id;
                    next.new_window_with_focus(window.name.clone(), leaves[0].clone(), false);
                    let added = next.windows.last_mut().expect("window just inserted");
                    window.id = added.id;
                    *added = window;
                    next.order_link(link, before)?;
                }
                if let Some(name) = focus
                    && !next.focus_with(&name, true)
                {
                    return Err("source focus changed".into());
                }
            }
        }
        if !names.is_empty() {
            return Err("source window changed".into());
        }
        // The previous actor will not service a new request until this
        // transaction completes. All new pane messages follow Move.
        self.workspace = next;
        for mut entry in batch.panes.drain(..) {
            let name = entry.handle.name().to_string();
            let id = self.next_pane_id;
            self.next_pane_id += 1;
            entry.handle.move_to(
                id,
                PaneCtx {
                    notify: self.notifier.clone(),
                    relay: self.relay.clone(),
                    pacing: self.pacing.clone(),
                },
            );
            self.register(name, entry.handle, entry.opts);
        }
        Ok(self.moved())
    }

    fn moved(&mut self) -> SessionTree {
        self.schedule_save();
        self.fanout(StreamEvent::Layout);
        self.snapshot_tree()
    }
}

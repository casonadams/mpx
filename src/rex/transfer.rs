//! Logical windows consist of one or more native window trees. Their
//! public ids move with the PTYs, even when native pane numbers collide.
use super::host::Host;
use super::layers::Stack;
use super::peers::Connection;
use super::session::{Block, Divider, Session, WindowIds};
use super::{Error, Result, flag, required};
use crate::daemon::{DaemonState, Landing};
use crate::layout::{LayoutNode, Window};
use crate::protocol::{LayoutPlacement, PaneId, SessionTree};
use serde_json::{Value, json};
use std::sync::Arc;

struct Layer {
    window: Window,
    ids: WindowIds,
    splits: Vec<Divider>,
}

pub(super) struct Contents {
    pub wid: String,
    pub blocks: Vec<Block>,
    layers: Vec<Layer>,
    stack: Option<Stack>,
    focus: String,
    split: Option<LayoutPlacement>,
    next: Option<String>,
}

/// The sibling can itself be a subtree. Remember the outside leaves of
/// that subtree, so edits to an unrelated pane survive an undo.
fn sibling(node: &LayoutNode, target: &str) -> Option<LayoutPlacement> {
    let LayoutNode::Split {
        direction,
        ratio,
        left,
        right,
    } = node
    else {
        return None;
    };
    let before = left.has_leaf(target);
    let (child, other) = if before { (left, right) } else { (right, left) };
    if matches!(child.as_ref(), LayoutNode::Split { .. }) {
        return sibling(child, target);
    }
    let leaves = other.all_leaves();
    Some(LayoutPlacement::Split {
        first: leaves.first()?.clone(),
        last: leaves.last()?.clone(),
        direction: *direction,
        ratio: *ratio,
        before,
        balance: false,
    })
}

impl Session {
    pub(super) fn local(&self) -> Result<&Arc<DaemonState>> {
        self.client.daemon().ok_or_else(|| {
            Error::conflict("live pane moves require a session created by this server")
        })
    }

    pub(super) fn before(&self, wid: &str) -> Result<usize> {
        self.windows()
            .into_iter()
            .find(|l| self.ids.windows[&l.id].id == wid)
            .map(|l| l.id)
            .ok_or_else(|| Error::missing("destination window not found"))
    }
}

impl Contents {
    pub fn collect(s: &Session, wid: &str, only: Option<&str>) -> Result<Self> {
        let (_, selected) = s.window(wid)?;
        let focus = only
            .or(selected.focused.as_deref())
            .ok_or_else(|| Error::missing("window has no focused block"))?
            .to_owned();
        let mut layers = Vec::new();
        let mut blocks = Vec::new();
        let mut split = None;
        for (l, w) in s.tree.workspace.linked() {
            let ids = &s.ids.windows[&l.id];
            if ids.id != wid || only.is_some_and(|name| !w.contains(name)) {
                continue;
            }
            let mut window = w.clone();
            if let Some(name) = only
                && w.pane_count() > 1
            {
                split = w.root.as_ref().and_then(|root| sibling(root, name));
                window.root = Some(LayoutNode::leaf(name.to_owned()));
                window.focused = Some(name.to_owned());
                window.focus_history.clear();
                window.zoomed = false;
            }
            for name in window.leaves() {
                let mut b = s
                    .ids
                    .blocks
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| Error::conflict("pane changed"))?;
                b.claims = Default::default();
                b.desired.clear();
                blocks.push(b);
            }
            layers.push(Layer {
                window,
                ids: ids.clone(),
                splits: s.ids.splits[&l.id].clone(),
            });
        }
        let mut order = s.windows().into_iter().map(|l| &s.ids.windows[&l.id].id);
        let _ = order.find(|id| id.as_str() == wid);
        let next = order.next().cloned();
        Ok(Self {
            wid: wid.into(),
            layers,
            blocks,
            stack: s.ids.stacks.get(wid).cloned(),
            split,
            next,
            focus,
        })
    }

    pub fn selection(&self) -> Vec<(String, PaneId)> {
        self.blocks
            .iter()
            .map(|b| (b.name.clone(), b.pane))
            .collect()
    }

    pub fn place(&self, dst: &Session, before: Option<usize>, focus: bool) -> Landing {
        let windows = self.layers.iter().map(|l| l.window.clone()).collect();
        let focus = (focus || dst.windows().is_empty()).then(|| self.focus.clone());
        Landing::Windows {
            windows,
            before,
            focus,
        }
    }

    pub fn restore(&self, s: &Session) -> Landing {
        if let Some(place @ LayoutPlacement::Split { first, last, .. }) = &self.split
            && s.tree.workspace.linked().any(|(l, w)| {
                s.ids.windows[&l.id].layer == self.layers[0].ids.layer
                    && w.contains(first)
                    && w.contains(last)
            })
        {
            return Landing::Split(place.clone());
        }
        let before = self.next.as_deref().and_then(|w| s.before(w).ok());
        self.place(s, before, true)
    }

    pub fn install(&self, s: &mut Session, tree: SessionTree, owner: Option<&str>) -> Result<()> {
        s.apply(tree, Vec::new())?;
        for b in &self.blocks {
            let native = s
                .ids
                .blocks
                .get_mut(&b.name)
                .ok_or_else(|| Error::conflict("missing moved pane"))?;
            let pane = native.pane;
            *native = b.clone();
            native.pane = pane;
            if let Some(client) = owner {
                native
                    .claims
                    .change(client, super::ownership::Action::Request);
            }
        }
        for layer in &self.layers {
            let link = s.link_for(layer.window.focused.as_deref().unwrap_or(&self.focus))?;
            s.ids.windows.insert(link, layer.ids.clone());
            let current = s.ids.splits.entry(link).or_default();
            let added = std::mem::replace(current, layer.splits.clone());
            for d in added {
                if !current.iter().any(|a| a.id == d.id) {
                    current.push(d)
                }
            }
        }
        if let Some(stack) = &self.stack {
            s.ids.stacks.insert(self.wid.clone(), stack.clone());
        }
        s.reconcile(Vec::new());
        s.show_layer(s.link_for(&self.focus)?);
        Ok(())
    }
}

impl Host {
    pub(super) async fn departed(&self, s: &Session, contents: &Contents, held: bool) {
        let sid = &s.ids.id;
        let mut streams = self.streams.lock().await;
        for b in &contents.blocks {
            streams.drop_block(sid, &b.id);
            if !held {
                self.event(sid, "block_closed", json!({"block_id":b.id}));
            }
        }
    }

    pub(super) fn arrived(&self, s: &Session, contents: &Contents) {
        let sid = &s.ids.id;
        for b in &contents.blocks {
            self.event(sid, "block_created", json!({"block_id":b.id}));
        }
    }

    pub(super) async fn transfer_window(&self, c: &Connection, p: &Value) -> Result<Value> {
        let sid = required(p, "session_id")?;
        let to = required(p, "to_session_id")?;
        if sid == to {
            return Err(Error::bad("destination must be a different session"));
        }
        let wid = required(p, "window_id")?;
        let focus = if p["focus"].is_null() {
            false
        } else {
            flag(p, "focus", false)?
        };
        let _guard = self.creating.lock().await;
        let src = self.attached(c, sid).await?;
        let dst = self.attached(c, to).await?;
        let (mut src, mut dst) = (src.lock().await, dst.lock().await);
        let before = p["before_window_id"]
            .as_str()
            .map(|w| dst.before(w))
            .transpose()?;
        let contents = Contents::collect(&src, wid, None)?;
        self.opts
            .limits
            .check(0, dst.windows().len() + 1, contents.blocks.len(), 0)?;
        let place = contents.place(&dst, before, focus);
        let (source, moved) = src
            .local()?
            .transfer(contents.selection(), dst.local()?.clone(), place)
            .await
            .map_err(Error::conflict)?;
        src.apply(source, Vec::new())?;
        contents.install(&mut dst, moved, c.joined.contains(to).then_some(&c.id))?;
        self.departed(&src, &contents, false).await;
        self.arrived(&dst, &contents);
        self.changed(&mut src).await;
        self.changed(&mut dst).await;
        Ok(json!({"revision":src.ids.revision,"to_revision":dst.ids.revision}))
    }
}

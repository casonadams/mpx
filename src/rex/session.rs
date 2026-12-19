//! Identity translation between native multiplexers and the public view.
//! A session owns a persistent connection. Reusing its filesystem path can
//! never rebind that connection to a replacement daemon.
use crate::client::Client;
use crate::layout::{Direction, LayoutNode};
use crate::protocol::{PaneId, SessionTree};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};

use super::layout::NewBlock;
use super::{CREATOR, Error, Result, SHELL, id};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Block {
    pub id: String,
    pub name: String,
    pub label: String,
    pub pane: PaneId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walkthrough: Option<super::onboarding::Walkthrough>,
    #[serde(skip)]
    pub claims: super::ownership::Claims,
    #[serde(skip)]
    pub unfocused: bool,
    #[serde(skip)]
    pub cell: Option<(u16, u16)>,
    #[serde(skip)]
    pub desired: HashMap<String, super::ownership::Preferences>,
    #[serde(skip)]
    pub theme: Option<std::sync::Arc<Value>>,
    #[serde(skip)]
    pub tracking: Option<Box<super::monitor::Tracking>>,
}

impl Block {
    pub fn target(&self) -> String {
        format!("%{}", self.pane)
    }
    pub fn summary(&self, host: &str) -> Value {
        let (creator, flavor) = if self.walkthrough.is_some() {
            (super::onboarding::CREATOR, super::onboarding::FLAVOR)
        } else {
            (CREATOR, SHELL)
        };
        let mut v = json!({"block_id":self.id, "label":self.label, "host_id":host,
            "creator_name":creator,"flavor":flavor});
        if let Some(owner) = self.claims.owner() {
            v["owner"] = json!(owner)
        }
        v
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct WindowIds {
    pub id: String,
    pub layer: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Divider {
    pub id: String,
    pub first: String,
    pub last: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Identity {
    pub id: String,
    pub revision: u64,
    pub blocks: HashMap<String, Block>,
    pub windows: HashMap<usize, WindowIds>,
    pub splits: HashMap<usize, Vec<Divider>>,
    #[serde(default)]
    pub stacks: HashMap<String, super::layers::Stack>,
}

impl Default for Identity {
    fn default() -> Self {
        Self {
            id: id("session"),
            revision: 0,
            blocks: HashMap::new(),
            windows: HashMap::new(),
            splits: HashMap::new(),
            stacks: HashMap::new(),
        }
    }
}

// Both projections are rebuilt from a committed native tree. Never keep
// indices across a move, a close, or an attachment to another session.
struct Placement {
    pane: usize,
    first_link: Option<usize>,
}

pub(super) struct Session {
    pub announced: super::events::Windows,
    pub client: Client,
    pub endpoint: String,
    pub socket_name: String,
    pub native: Option<super::persist::NativeSettings>,
    pub hidden: bool,
    pub host: String,
    pub tree: SessionTree,
    pub ids: Identity,
    placements: HashMap<Box<str>, Placement>,
    pub layer_positions: HashMap<Box<str>, usize>,
    /// Briefly retain the association for exit notices queued behind a close.
    pub retired: VecDeque<Block>,
    pub captures: super::terminal::Captures,
    pub gestures: HashMap<String, super::input::Gesture>,
    pub files: super::copy::Storage,
}

impl Session {
    pub fn new(
        client: Client,
        endpoint: crate::ipc::SessionEndpoint,
        tree: SessionTree,
        host: String,
        ids: Identity,
    ) -> Self {
        let mut session = Self {
            announced: Default::default(),
            client,
            endpoint: endpoint.endpoint,
            socket_name: endpoint.name,
            native: None,
            tree,
            host,
            hidden: false,
            ids,
            placements: HashMap::new(),
            layer_positions: HashMap::new(),
            retired: VecDeque::new(),
            captures: Default::default(),
            gestures: Default::default(),
            files: Default::default(),
        };
        session.reconcile(Vec::new());
        session
    }

    pub fn summary(&self) -> Value {
        #[cfg(unix)]
        if std::path::Path::new(&self.endpoint).is_absolute() {
            return json!({"session_id":self.ids.id, "label":self.tree.workspace.name,
                "mpx_native_socket":self.endpoint});
        }
        json!({"session_id":self.ids.id, "label":self.tree.workspace.name})
    }

    pub async fn refresh(&mut self) -> Result<bool> {
        let tree = self.client.session_tree().await?;
        self.apply(tree, Vec::new())
    }

    pub fn apply(&mut self, mut tree: SessionTree, fresh: Vec<NewBlock>) -> Result<bool> {
        if tree.instance != self.tree.instance {
            return Err(Error::conflict("session daemon changed"));
        }
        tree.panes.sort_unstable();
        if tree.workspace == self.tree.workspace && tree.panes == self.tree.panes {
            return Ok(false);
        }
        self.tree = tree;
        self.reconcile(fresh);
        self.ids.revision += 1;
        Ok(true)
    }

    pub(super) fn reconcile(&mut self, fresh: Vec<NewBlock>) {
        self.tree.panes.sort_unstable();
        self.placements.clear();
        let mut old = std::mem::take(&mut self.ids.blocks);
        for (index, (name, pane)) in self.tree.panes.iter().enumerate() {
            let block = if let Some(block) = old.remove(name).filter(|b| b.pane == *pane) {
                block
            } else {
                let initial = fresh.iter().find(|b| b.name == *name);
                Block {
                    id: initial.map_or_else(|| id("block"), |b| b.block_id.clone()),
                    label: initial.map_or_else(|| name.clone(), |b| b.label.clone()),
                    name: name.clone(),
                    pane: *pane,
                    walkthrough: initial.and_then(|b| b.walkthrough.clone()),
                    claims: Default::default(),
                    unfocused: false,
                    cell: initial.and_then(|b| b.cell),
                    desired: HashMap::new(),
                    theme: initial.and_then(|b| b.theme.clone()).map(Into::into),
                    tracking: None,
                }
            };
            self.placements.insert(
                block.id.as_str().into(),
                Placement {
                    pane: index,
                    first_link: None,
                },
            );
            self.ids.blocks.insert(name.clone(), block);
        }
        // Owner and size proposals only belong to live blocks.
        for (_, mut b) in old {
            b.desired.clear();
            b.claims = Default::default();
            self.retired.push_back(b);
        }
        while self.retired.len() > 128 {
            self.retired.pop_front();
        }
        let mut windows = std::mem::take(&mut self.ids.windows);
        let mut splits = std::mem::take(&mut self.ids.splits);
        for (link, window) in self.tree.workspace.linked() {
            let ids = windows.remove(&link.id).unwrap_or_else(|| WindowIds {
                id: id("window"),
                layer: id("layer"),
            });
            self.ids.windows.insert(link.id, ids);
            let mut old = splits.remove(&link.id).unwrap_or_default();
            let mut next = Vec::new();
            if let Some(root) = &window.root {
                for name in root.leaves() {
                    if let Some(block) = self.ids.blocks.get(name)
                        && let Some(position) = self.placements.get_mut(block.id.as_str())
                    {
                        position.first_link.get_or_insert(link.id);
                    }
                }
                dividers(root, &mut old, &mut next);
            }
            self.ids.splits.insert(link.id, next);
        }
        self.sync_layers();
    }

    pub fn block(&self, id: &str) -> Result<&Block> {
        self.placements
            .get(id)
            .and_then(|p| self.ids.blocks.get(&self.tree.panes[p.pane].0))
            .ok_or_else(|| Error::missing("block not found"))
    }
    pub fn block_mut(&mut self, id: &str) -> Result<&mut Block> {
        self.placements
            .get(id)
            .and_then(|p| self.ids.blocks.get_mut(&self.tree.panes[p.pane].0))
            .ok_or_else(|| Error::missing("block not found"))
    }
    pub fn active_block(&self) -> Result<&Block> {
        self.active_window_id()
            .and_then(|id| self.visible_focus(id))
            .and_then(|w| w.focused.as_ref())
            .and_then(|n| self.ids.blocks.get(n))
            .ok_or_else(|| Error::missing("no focused block"))
    }
    pub fn window_id(&self, block: &Block) -> Option<&str> {
        let link = self.placements.get(block.id.as_str())?.first_link?;
        self.ids.windows.get(&link).map(|ids| ids.id.as_str())
    }
    pub fn describe(&self, block: &Block) -> Value {
        let mut summary = block.summary(&self.host);
        if let Some(w) = self.window_id(block) {
            summary["placement"] = json!("placed");
            summary["window_id"] = json!(w);
        } else {
            summary["placement"] = json!("detached");
        }
        summary
    }

    pub fn list_blocks(&self) -> Vec<Value> {
        let mut blocks: Vec<_> = self.ids.blocks.values().collect();
        blocks.sort_unstable_by_key(|b| b.pane);
        blocks
            .into_iter()
            .map(|b| self.describe(b))
            .chain(self.files.list(&self.host))
            .collect()
    }
    pub fn view(&self) -> Value {
        let mut view = self.summary();
        view["revision"] = json!(self.ids.revision);
        view["mpx_balanced_splits"] = json!(true);
        if let Some(w) = self.active_window_id() {
            view["active_window_id"] = json!(w)
        }
        view["windows"] = Value::Array(
            self.windows()
                .iter()
                .map(|l| self.window_view(&self.ids.windows[&l.id]))
                .collect(),
        );
        view
    }

    pub fn layout(
        &self,
        node: &LayoutNode,
        rect: [f64; 4],
        dividers: &mut std::slice::Iter<'_, Divider>,
    ) -> Value {
        match node {
            LayoutNode::Leaf { name } => {
                json!({"rect":rect,"block_id":self.ids.blocks.get(name).map(|b|&b.id)})
            }
            LayoutNode::Split {
                direction,
                ratio,
                left,
                right,
            } => {
                let id = dividers.next().map(|d| &d.id);
                let horizontal = *direction == Direction::Horizontal;
                let key = if horizontal { "horizontal" } else { "vertical" };
                let axis = usize::from(!horizontal);
                let mut a = rect;
                let mut b = rect;
                // Use the shortest decimal representation of the native f32
                // to avoid injecting its binary rounding into nested bounds.
                let ratio: f64 = ratio.to_string().parse().unwrap_or(0.5);
                a[axis + 2] *= ratio;
                b[axis] += a[axis + 2];
                b[axis + 2] -= a[axis + 2];
                let before = self.layout(left, a, dividers);
                let after = self.layout(right, b, dividers);
                json!({"rect":rect,"split":{"split_id":id,"direction":key,"ratio":ratio,"before":before,"after":after}})
            }
        }
    }
}

/// A surviving pair of leaves on opposite sides identifies its common
/// ancestor even if an edit has shifted that ancestor's path in the tree.
fn dividers(node: &LayoutNode, old: &mut Vec<Divider>, out: &mut Vec<Divider>) {
    if let LayoutNode::Split { left, right, .. } = node {
        let index = old
            .iter()
            .position(|d| left.has_leaf(&d.first) && right.has_leaf(&d.last));
        let divider = index
            .map(|i| old.swap_remove(i))
            .unwrap_or_else(|| Divider {
                id: id("split"),
                first: left.all_leaves().remove(0),
                last: right.all_leaves().remove(0),
            });
        out.push(divider);
        dividers(left, old, out);
        dividers(right, old, out);
    }
}

//! Stage a whole tree before publishing it to clients. Even a command which
//! exits immediately is present in the reply, before its queued exit notice.
use std::collections::{HashMap, HashSet};

use super::Session;
use crate::layout::{LayoutNode, Workspace};
use crate::protocol::{LayoutEdit, LayoutPlacement, Response, SessionTree};

impl Session {
    pub(super) fn tree(&self) -> Response {
        Response::SessionTree(Box::new(self.snapshot_tree()))
    }

    pub(super) fn snapshot_tree(&self) -> SessionTree {
        SessionTree {
            instance: self.instance.clone(),
            workspace: self.workspace.clone(),
            panes: self
                .nodes
                .iter()
                .map(|(name, e)| (name.clone(), e.handle.id()))
                .collect(),
        }
    }

    pub(super) async fn edit(&mut self, mut edit: LayoutEdit) -> Result<(), String> {
        validate(&edit.layout, 0)?;
        let mut fresh = HashSet::new();
        for opts in &edit.panes {
            self.check_name(&opts.name)?;
            if let Some((cols, rows)) = opts.startup.as_deref().and_then(|s| s.size) {
                crate::clients::check_size(cols, rows)?;
                if u32::from(cols) * u32::from(rows) > 1_000_000 {
                    return Err("terminal size exceeds one million cells".into());
                }
            }
            if !fresh.insert(opts.name.clone()) {
                return Err("duplicate pane".into());
            }
        }
        let mut next = self.workspace.clone();
        let mut moving = HashMap::new();
        for leaf in edit.layout.all_leaves() {
            if fresh.remove(&leaf) {
                continue;
            }
            if !leaf.starts_with('%') {
                return Err("each new pane must have one matching spawn".into());
            }
            let name = self.target_name(&leaf)?;
            if !self.nodes.contains_key(&name) || moving.values().any(|v| v == &name) {
                return Err("invalid or repeated source pane".into());
            }
            next.remove(&name);
            moving.insert(leaf, name);
        }
        if !fresh.is_empty() {
            return Err("unplaced pane".into());
        }
        edit.layout.map_leaves(&mut |leaf| {
            if let Some(name) = moving.get(leaf) {
                leaf.clone_from(name);
            }
        });
        let mut anchor = self.active_pane();
        if let LayoutPlacement::Split { first, last, .. } = &mut edit.placement {
            *first = self.target_name(first)?;
            *last = self.target_name(last)?;
            anchor = Some(first.clone());
        }
        place(&mut next, edit.layout, edit.placement, edit.focus)?;
        let cwd = match anchor.and_then(|a| self.nodes.get(&a)) {
            Some(entry) if edit.panes.iter().any(|p| p.cwd.is_none()) => {
                entry.handle.cwd().await.ok().flatten()
            }
            _ => None,
        };
        let previous = std::mem::replace(&mut self.workspace, next);
        let mut started = Vec::new();
        for mut opts in edit.panes {
            self.resolve_command(&mut opts);
            let size = opts
                .startup
                .as_deref()
                .and_then(|s| s.size)
                .unwrap_or_else(|| self.pane_size(&opts.name));
            let id = self.next_pane_id;
            // Never reuse an id after rollback. A late exit belongs only to that process.
            self.next_pane_id += 1;
            let dir = opts.cwd.clone().or_else(|| cwd.clone());
            match self.spawn_pane(&opts.name, id, &opts, dir, Vec::new(), size) {
                Ok(handle) => started.push((handle, opts)),
                Err(e) => {
                    self.workspace = previous;
                    for (handle, _) in started {
                        drop(handle.request_kill());
                    }
                    return Err(e);
                }
            }
        }
        for (handle, opts) in started {
            self.register(opts.name.clone(), handle, opts);
        }
        Ok(())
    }
}

fn validate(node: &LayoutNode, depth: usize) -> Result<(), String> {
    if let LayoutNode::Split {
        ratio, left, right, ..
    } = node
    {
        if depth >= 32 || !(*ratio > 0. && *ratio < 1.) {
            return Err("invalid split depth or ratio".into());
        }
        validate(left, depth + 1)?;
        validate(right, depth + 1)?;
    }
    Ok(())
}

pub(super) fn place(
    workspace: &mut Workspace,
    tree: LayoutNode,
    placement: LayoutPlacement,
    focus: bool,
) -> Result<(), String> {
    let pane = tree.all_leaves().remove(0);
    match placement {
        LayoutPlacement::Detached => return Ok(()),
        LayoutPlacement::Window { label } => {
            let number = workspace.new_window_with_focus(label.clone(), pane.clone(), focus);
            workspace.rename_window(number, label);
            workspace.windows.last_mut().expect("just inserted").root = Some(tree);
        }
        LayoutPlacement::Split {
            first,
            last,
            direction,
            ratio,
            before,
        } => {
            if !(ratio > 0. && ratio < 1.) {
                return Err("invalid split ratio".into());
            }
            let window = workspace
                .windows
                .iter_mut()
                .find(|w| w.contains(&first) && w.contains(&last))
                .ok_or("split anchor disappeared")?;
            // A split must reveal both sides even when focus stays put.
            window.zoomed = false;
            let root = window.root.as_mut().ok_or("split anchor disappeared")?;
            let anchor = common_ancestor(root, &first, &last);
            let mut old = anchor.clone();
            let mut new = tree;
            if before {
                std::mem::swap(&mut old, &mut new);
            }
            *anchor = LayoutNode::Split {
                direction,
                ratio,
                left: Box::new(old),
                right: Box::new(new),
            };
        }
    }
    if focus {
        workspace.focus(&pane);
    }
    Ok(())
}

fn common_ancestor<'a>(node: &'a mut LayoutNode, first: &str, last: &str) -> &'a mut LayoutNode {
    let go_left = match &*node {
        LayoutNode::Split { left, .. } if left.has_leaf(first) && left.has_leaf(last) => true,
        LayoutNode::Split { right, .. } if right.has_leaf(first) && right.has_leaf(last) => false,
        _ => return node,
    };
    let LayoutNode::Split { left, right, .. } = node else {
        unreachable!()
    };
    common_ancestor(if go_left { left } else { right }, first, last)
}

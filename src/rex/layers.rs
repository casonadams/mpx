//! Each layer is one native layout tree. The Rex view groups the trees
//! into a window and keeps their stacking order separate from keyboard focus.
//! A native attach can still reach every PTY even with the server offline.
use super::session::{Session, WindowIds};
use super::{Error, Result, flag, id, required};
use crate::layout::{LayoutNode, Link, Window};
use crate::protocol::{LayoutEdit, LayoutPlacement};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(super) type Bounds = [f64; 4];
const FULL: Bounds = [0., 0., 1., 1.];

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Stack {
    pub label: String,
    tiled: String,
    front_to_back: Vec<String>,
    floating: Vec<Floating>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Floating {
    id: String,
    bounds: Bounds,
    minimized: bool,
}

pub(super) fn bounds(p: &Value) -> Result<Bounds> {
    // Serde's struct visitor accepts either a named object or a sequence
    // in field order. Both forms have the same limits on the wire.
    #[derive(Deserialize)]
    struct Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }
    let Rect { x, y, w, h } =
        Rect::deserialize(&p["bounds"]).map_err(|_| Error::bad("expected a layer rectangle"))?;
    if x < 0. || y < 0. || w <= 0. || h <= 0. || x + w > 1. || y + h > 1. {
        return Err(Error::bad(
            "bounds must be a positive rectangle within the window",
        ));
    }
    Ok([x, y, w, h])
}

impl Stack {
    fn focus(&mut self, layer: &str) {
        self.front_to_back.retain(|l| l != layer);
        self.front_to_back.insert(0, layer.into());
    }

    fn selected(&self) -> Option<&str> {
        self.front_to_back
            .iter()
            .find(|id| !self.floating.iter().any(|l| l.id == **id && l.minimized))
            .map(String::as_str)
    }

    fn place(&mut self, layer: &str, above: bool, relative: Option<&str>) -> Result<()> {
        let src = self
            .floating
            .iter()
            .position(|l| l.id == layer)
            .ok_or_else(|| Error::bad("expected a floating layer"))?;
        if relative == Some(layer) {
            return Ok(());
        }
        let dst = if let Some(other) = relative {
            self.floating
                .iter()
                .position(|l| l.id == other)
                .ok_or_else(|| Error::bad("expected a floating layer in the same window"))?
                + usize::from(above)
        } else if above {
            self.floating.len()
        } else {
            0
        };
        let layer = self.floating.remove(src);
        self.floating.insert(dst - usize::from(src < dst), layer);
        Ok(())
    }
}

impl Session {
    pub fn active_window_id(&self) -> Option<&str> {
        let ws = &self.tree.workspace;
        Some(&self.ids.windows.get(&ws.links.get(ws.active_idx)?.id)?.id)
    }

    /// A window keeps its place even when its tiled layout has no panes.
    pub fn windows(&self) -> Vec<&Link> {
        if self.ids.stacks.is_empty() {
            return self.tree.workspace.links.iter().collect();
        }
        let mut seen = HashSet::new();
        let mut windows = Vec::new();
        for link in &self.tree.workspace.links {
            let w = &self.ids.windows[&link.id];
            if let Some(s) = self.ids.stacks.get(&w.id)
                && w.layer != s.tiled
                && self.layer_positions.contains_key(s.tiled.as_str())
            {
                continue;
            }
            if seen.insert(&w.id) {
                windows.push(link)
            }
        }
        windows
    }

    pub fn pane_count(&self, wid: &str) -> usize {
        self.tree
            .workspace
            .linked()
            .filter(|(l, _)| self.ids.windows[&l.id].id == wid)
            .map(|(_, w)| w.pane_count())
            .sum()
    }

    pub fn sync_layers(&mut self) {
        let ws = &self.tree.workspace;
        self.layer_positions.clear();
        for (pos, link) in ws.links.iter().enumerate() {
            let id = &self.ids.windows[&link.id].layer;
            self.layer_positions.insert(id.as_str().into(), pos);
        }
        if self.ids.stacks.is_empty() {
            return;
        }
        let live = &self.layer_positions;
        self.ids.stacks.retain(|_, stack| {
            stack.floating.retain(|l| live.contains_key(l.id.as_str()));
            stack
                .front_to_back
                .retain(|id| live.contains_key(id.as_str()));
            !stack.floating.is_empty()
        });
        if let Some(active) = ws
            .links
            .get(ws.active_idx)
            .and_then(|l| self.ids.windows.get(&l.id))
            && let Some(stack) = self.ids.stacks.get_mut(&active.id)
        {
            stack.focus(&active.layer)
        }
    }

    fn native_layer(&self, layer: &str) -> Option<(&Link, &Window)> {
        self.tree
            .workspace
            .linked_at(*self.layer_positions.get(layer)?)
    }

    pub fn window(&self, wid: &str) -> Result<(&Link, &Window)> {
        let layer = self.ids.stacks.get(wid).and_then(Stack::selected);
        self.tree
            .workspace
            .linked()
            .find(|(l, _)| {
                let ids = &self.ids.windows[&l.id];
                ids.id == wid && layer.is_none_or(|lid| ids.layer == lid)
            })
            .ok_or_else(|| Error::missing("window not found"))
    }

    pub fn visible_focus(&self, wid: &str) -> Option<&Window> {
        if self
            .ids
            .stacks
            .get(wid)
            .is_some_and(|s| s.selected().is_none())
        {
            return None;
        }
        self.window(wid).ok().map(|(_, w)| w)
    }

    fn layer_view(&self, lid: &str, kind: &str, rect: Bounds) -> Value {
        let mut layer = json!({"layer_id":lid,"kind":kind,"bounds":rect,"layout":null,"blocks":[]});
        if let Some((link, w)) = self.native_layer(lid)
            && let Some(root) = &w.root
        {
            let mut dividers = self.ids.splits[&link.id].iter();
            layer["layout"] = self.layout(root, rect, &mut dividers);
            layer["blocks"] = Value::Array(
                root.leaves()
                    .filter_map(|name| self.ids.blocks.get(name))
                    .map(|b| b.summary(&self.host))
                    .collect(),
            );
        }
        layer
    }

    pub fn window_label(&self, keys: &WindowIds) -> &str {
        let stack = self.ids.stacks.get(&keys.id);
        let tiled = stack.map_or(&keys.layer, |s| &s.tiled);
        self.native_layer(tiled)
            .map(|(_, w)| w.name.as_str())
            .or_else(|| stack.map(|s| s.label.as_str()))
            .unwrap_or_default()
    }

    pub fn window_view(&self, keys: &WindowIds) -> Value {
        let stack = self.ids.stacks.get(&keys.id);
        let tiled = stack.map_or(&keys.layer, |s| &s.tiled);
        let base = self.native_layer(tiled).map(|(_, w)| w);
        let label = base
            .map(|w| w.name.as_str())
            .or_else(|| stack.map(|s| s.label.as_str()))
            .unwrap_or_default();
        let focus = |w: &Window| {
            w.focused
                .as_ref()
                .and_then(|n| self.ids.blocks.get(n))
                .map(|b| &b.id)
        };
        let selected = match stack {
            None => base,
            Some(s) => s
                .selected()
                .and_then(|id| self.native_layer(id))
                .map(|(_, w)| w),
        };
        let mut win =
            json!({"window_id":keys.id,"label":label,"focused_block_id":selected.and_then(focus)});
        let mut layers = vec![self.layer_view(tiled, "tiled", FULL)];
        if let Some(stack) = stack {
            for f in &stack.floating {
                let mut v = self.layer_view(&f.id, "floating", f.bounds);
                if f.minimized {
                    v["state"] = json!("minimized")
                }
                layers.push(v);
            }
        }
        if let Some(block) = base.filter(|w| w.zoomed).and_then(focus) {
            win["tiled_zoomed_block_id"] = json!(block);
            win["zoomed_block_id"] = json!(block);
        }
        if let Some(block) = selected.filter(|w| w.zoomed).and_then(focus) {
            win["zoomed_block_id"] = json!(block);
        }
        win["layers"] = Value::Array(layers);
        win
    }

    fn stack(&self, wid: &str) -> Result<Stack> {
        if let Some(s) = self.ids.stacks.get(wid) {
            return Ok(s.clone());
        }
        let (link, w) = self.window(wid)?;
        let tiled = self.ids.windows[&link.id].layer.clone();
        Ok(Stack {
            label: w.name.clone(),
            front_to_back: vec![tiled.clone()],
            tiled,
            floating: Vec::new(),
        })
    }

    pub fn add_layer(
        &mut self,
        wid: &str,
        link: usize,
        rect: Bounds,
        focus: bool,
    ) -> Result<String> {
        let stack = self.stack(wid)?;
        let layer = self.ids.windows[&link].layer.clone();
        self.register_layer(wid, stack, link, layer.clone(), rect, focus);
        Ok(layer)
    }

    fn register_layer(
        &mut self,
        wid: &str,
        mut stack: Stack,
        link: usize,
        layer: String,
        rect: Bounds,
        focus: bool,
    ) {
        self.ids.windows.insert(
            link,
            WindowIds {
                id: wid.into(),
                layer: layer.clone(),
            },
        );
        stack.floating.push(Floating {
            id: layer.clone(),
            bounds: rect,
            minimized: false,
        });
        if focus {
            stack.focus(&layer)
        } else {
            stack.front_to_back.push(layer)
        }
        self.ids.stacks.insert(wid.into(), stack);
        self.sync_layers();
    }

    async fn float_block(&mut self, p: &Value) -> Result<String> {
        let rect = bounds(p)?;
        let b = self.block(required(p, "block_id")?)?;
        let name = b.name.clone();
        let target = b.target();
        let (link, w) = self
            .tree
            .workspace
            .linked()
            .find(|(_, w)| w.contains(&name))
            .ok_or_else(|| Error::missing("block is detached"))?;
        let keys = &self.ids.windows[&link.id];
        let wid = keys.id.clone();
        let stack = self.stack(&wid)?;
        if stack.tiled != keys.layer {
            return Err(Error::bad("block is already floating"));
        }
        let focused = w.focused.as_ref() == Some(&name) && stack.selected() == Some(&keys.layer);
        let link = if w.pane_count() == 1 {
            link.id
        } else {
            let edit = LayoutEdit {
                layout: LayoutNode::leaf(target),
                panes: Vec::new(),
                placement: LayoutPlacement::Window {
                    label: stack.label.clone(),
                },
                focus: focused && self.active_window_id() == Some(&wid),
            };
            let tree = self.client.edit_layout(edit).await?;
            self.apply(tree, Vec::new())?;
            self.link_for(&name)?
        };
        let layer = id("layer");
        self.register_layer(&wid, stack, link, layer.clone(), rect, focused);
        Ok(layer)
    }

    pub fn link_for(&self, name: &str) -> Result<usize> {
        self.tree
            .workspace
            .linked()
            .find(|(_, w)| w.contains(name))
            .map(|(l, _)| l.id)
            .ok_or_else(|| Error::missing("missing block placement"))
    }

    fn layer_window(&self, lid: &str) -> Result<String> {
        self.ids
            .windows
            .values()
            .find(|keys| keys.layer == lid)
            .map(|keys| keys.id.clone())
            .or_else(|| {
                self.ids
                    .stacks
                    .iter()
                    .find(|(_, s)| s.tiled == lid)
                    .map(|(k, _)| k.clone())
            })
            .ok_or_else(|| Error::missing("layer not found"))
    }

    pub fn show_layer(&mut self, link: usize) {
        let keys = &self.ids.windows[&link];
        if let Some(stack) = self.ids.stacks.get_mut(&keys.id) {
            if let Some(f) = stack.floating.iter_mut().find(|l| l.id == keys.layer) {
                f.minimized = false;
            }
            stack.focus(&keys.layer);
        }
    }

    async fn set_state(
        &mut self,
        wid: &str,
        stack: &mut Stack,
        lid: &str,
        p: &Value,
    ) -> Result<()> {
        let minimize = match required(p, "state")? {
            "normal" => false,
            "minimized" => true,
            _ => return Err(Error::bad("state must be normal or minimized")),
        };
        let focus = flag(p, "focus", false)?;
        if minimize && (focus || stack.tiled == lid) {
            return Err(Error::bad(
                "cannot minimize this layer with the requested focus",
            ));
        }
        let was_focused = stack.selected() == Some(lid);
        if let Some(f) = stack.floating.iter_mut().find(|f| f.id == lid) {
            f.minimized = minimize
        }
        if focus {
            let number = self
                .native_layer(lid)
                .ok_or_else(|| Error::bad("no block to focus"))?
                .0
                .number;
            if stack.tiled != lid {
                stack.place(lid, true, None)?
            }
            self.client.select_window(number).await?;
            stack.focus(lid);
        } else if was_focused
            && minimize
            && self.active_window_id() == Some(wid)
            && let Some(next) = stack.selected().and_then(|s| self.native_layer(s))
        {
            self.client.select_window(next.0.number).await?;
        }
        Ok(())
    }

    pub async fn layer_edit(&mut self, method: &str, p: &Value) -> Result<Value> {
        let revision = self.ids.revision;
        if method == "session.float_block" {
            let lid = self.float_block(p).await?;
            self.ids.revision = revision + 1;
            return Ok(json!({"revision":self.ids.revision,"layer_id":lid}));
        }
        let lid = required(p, "layer_id")?;
        let wid = self.layer_window(lid)?;
        let mut stack = self.stack(&wid)?;
        let old = stack.clone();
        if lid == stack.tiled && method != "session.set_layer_state" {
            return Err(Error::bad("expected a floating layer"));
        }
        match method {
            "session.close_layer" => {
                let number = self
                    .native_layer(lid)
                    .ok_or_else(|| Error::missing("layer not found"))?
                    .0
                    .number;
                self.client.kill_window(Some(number)).await?;
            }
            "session.lower_layer" | "session.raise_layer" => {
                stack.place(
                    lid,
                    method == "session.raise_layer",
                    p["relative_layer_id"].as_str(),
                )?;
            }
            "session.resize_layer" => {
                let f = stack
                    .floating
                    .iter_mut()
                    .find(|l| l.id == lid)
                    .ok_or_else(|| Error::bad("expected a floating layer"))?;
                f.bounds = bounds(p)?;
            }
            "session.set_layer_state" => self.set_state(&wid, &mut stack, lid, p).await?,
            _ => return Err(Error::method(method)),
        }
        let changed = old != stack;
        if changed && !stack.floating.is_empty() {
            self.ids.stacks.insert(wid, stack);
        }
        if self.refresh().await? || changed {
            self.ids.revision = revision + 1
        }
        Ok(json!({"revision":self.ids.revision}))
    }

    pub async fn close_window(&mut self, wid: &str) -> Result<()> {
        let targets = self
            .tree
            .workspace
            .linked()
            .filter(|(l, _)| self.ids.windows[&l.id].id == wid)
            .map(|(l, _)| l.number)
            .collect::<Vec<_>>();
        for number in targets.into_iter().rev() {
            self.client.kill_window(Some(number)).await?;
        }
        Ok(())
    }
}

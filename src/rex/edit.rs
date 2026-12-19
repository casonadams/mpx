//! Rex workspace mutations. Pane references are resolved to numeric targets
//! on the same connection used for the transaction.
use super::session::Session;
use super::{Error, Result, flag, id, label, layout, required};
use crate::layout::{LayoutNode, Rect, wrap_step};
use crate::protocol::{LayoutEdit, LayoutPlacement, PaneRequest, Request, SessionRequest, Side};
use crate::tui::panes::find_directional;
use serde_json::{Value, json};

pub(super) struct Creation {
    pub plan: layout::Plan,
    window: Option<String>,
    layer: Option<(String, super::layers::Bounds)>,
    anchor: Option<String>,
}

impl Creation {
    pub fn check(&self, s: &Session, limits: super::Limits, total: usize) -> Result<()> {
        let extra = self.plan.blocks.len();
        let windows = if self.window.is_some() {
            s.windows().len() + 1
        } else {
            0
        };
        let panes = match &self.plan.edit.placement {
            LayoutPlacement::Detached => 0,
            LayoutPlacement::Window { .. } => {
                extra + self.layer.as_ref().map_or(0, |(wid, _)| s.pane_count(wid))
            }
            LayoutPlacement::Split { first, .. } => {
                let leaf = s
                    .ids
                    .blocks
                    .values()
                    .find(|b| b.target() == *first)
                    .ok_or_else(|| Error::missing("missing anchor"))?;
                let wid = s
                    .window_id(leaf)
                    .ok_or_else(|| Error::missing("anchor window not found"))?;
                s.pane_count(wid) + extra
            }
        };
        limits.check(0, windows, panes, total + extra)
    }

    pub fn window(p: &Value, server: &str, shell: &str) -> Result<Self> {
        let window = id("window");
        let fallback = format!("Window {}", &window[window.len() - 8..]);
        let label = label(p, "window_label", &fallback)?;
        let placement = LayoutPlacement::Window { label };
        let plan = layout::plan(p, placement, server, shell)?;
        Ok(Self {
            plan,
            window: Some(window),
            layer: None,
            anchor: None,
        })
    }
}

impl Session {
    fn anchor(&self, p: &Value) -> Result<String> {
        match (p["anchor_id"].as_str(), p["window_id"].as_str()) {
            (Some(_), Some(_)) => Err(Error::bad("specify either anchor_id or window_id")),
            (Some(id), None) => Ok(id.into()),
            (None, Some(w)) => self
                .window(w)?
                .1
                .focused
                .as_ref()
                .and_then(|name| self.ids.blocks.get(name))
                .map(|b| b.id.clone())
                .ok_or_else(|| Error::missing("no focused block")),
            _ => Ok(self.active_block()?.id.clone()),
        }
    }

    fn placement(&self, anchor: &str, p: &Value, creating: bool) -> Result<LayoutPlacement> {
        let (direction, ratio) = if creating {
            layout::split_border(p)?
        } else {
            layout::border(p)?
        };
        let before = match p["side"].as_str().unwrap_or("after") {
            "before" => true,
            "after" => false,
            _ => return Err(Error::bad("expected before or after")),
        };
        let (first, last) = if anchor.starts_with("split:") {
            let d = self
                .ids
                .splits
                .values()
                .flatten()
                .find(|d| d.id == anchor)
                .ok_or_else(|| Error::missing("split not found"))?;
            (
                self.ids.blocks[&d.first].target(),
                self.ids.blocks[&d.last].target(),
            )
        } else {
            let block = self.block(anchor)?;
            if self.window_id(block).is_none() {
                return Err(Error::conflict("anchor is detached"));
            }
            (block.target(), block.target())
        };
        Ok(LayoutPlacement::Split {
            first,
            last,
            direction,
            ratio,
            before,
            balance: creating
                && self.client.daemon().is_some()
                && (p["ratio"].is_null() || p["ratio"].as_f64() == Some(0.)),
        })
    }

    pub fn creation(&self, method: &str, p: &Value, server: &str, shell: &str) -> Result<Creation> {
        let (placement, anchor) = match method {
            "session.new_window" => return Creation::window(p, server, shell),
            "session.new_layer" => {
                let wid = p["window_id"]
                    .as_str()
                    .or_else(|| self.active_window_id())
                    .ok_or_else(|| Error::missing("no active window"))?;
                let rect = super::layers::bounds(p)?;
                let label = self.window(wid)?.1.name.clone();
                let mut plan = layout::plan(p, LayoutPlacement::Window { label }, server, shell)?;
                plan.edit.focus = flag(p, "focus", false)?;
                return Ok(Creation {
                    plan,
                    window: None,
                    anchor: None,
                    layer: Some((wid.into(), rect)),
                });
            }
            "session.new_split" => {
                required(p, "side")?;
                let a = self.anchor(p)?;
                (self.placement(&a, p, true)?, Some(a))
            }
            _ => (LayoutPlacement::Detached, None),
        };
        Ok(Creation {
            plan: layout::plan(p, placement, server, shell)?,
            window: None,
            layer: None,
            anchor,
        })
    }

    fn split_ids(&self) -> Vec<String> {
        self.tree
            .workspace
            .links
            .iter()
            .flat_map(|l| self.ids.splits[&l.id].iter().map(|s| s.id.clone()))
            .collect()
    }

    pub async fn create(&mut self, creation: Creation) -> Result<Value> {
        let Creation {
            plan,
            window,
            layer,
            anchor,
        } = creation;
        let before = self.split_ids();
        let blocks: Vec<_> = plan.blocks.iter().map(|b| b.block_id.clone()).collect();
        let focus = plan.edit.focus;
        let tree = self.client.edit_layout(plan.edit).await?;
        let mut fresh = plan.blocks;
        let inputs: Vec<_> = fresh
            .iter_mut()
            .filter_map(|b| Some((b.block_id.clone(), b.initial_input.take()?)))
            .collect();
        self.apply(tree, fresh)?;
        // These keystrokes are deliberately absent from the launch options
        // and snapshots. Never issue them again on reconnect or restore.
        for (id, text) in inputs {
            let target = self.block(&id)?.target();
            self.client.send_input(&target, &text).await?;
        }
        let mut result = json!({"revision":self.ids.revision});
        if let Some((wid, rect)) = layer {
            let link = self.link_for(&self.block(&blocks[0])?.name)?;
            let lid = self.add_layer(&wid, link, rect, focus)?;
            result["layer_id"] = json!(lid);
        } else if let Some(id) = window {
            let link = self.link_for(&self.block(&blocks[0])?.name)?;
            self.ids.windows.get_mut(&link).expect("reconciled").id = id.clone();
            result["window_id"] = json!(id);
        } else if let Some(anchor) = anchor {
            result["anchor_id"] = json!(anchor);
        } else {
            result["block_id"] = json!(blocks[0]);
            return Ok(result);
        }
        result["block_ids"] = json!(blocks);
        let added: Vec<_> = self
            .split_ids()
            .into_iter()
            .filter(|i| !before.contains(i))
            .collect();
        if !added.is_empty() {
            result["split_ids"] = json!(added);
        }
        Ok(result)
    }

    /// Move the live process into its own focused window in one layout edit.
    /// Do not detach first. A stale target or a window limit must leave the
    /// original split intact, including the pane's stream and ownership.
    pub(super) async fn break_pane(&mut self, p: &Value, limits: super::Limits) -> Result<Value> {
        let source = required(p, "window_id")?;
        let block = self.block(required(p, "block_id")?)?;
        if self.window_id(block) != Some(source) {
            return Err(Error::conflict("The selected pane moved to another tab."));
        }
        if self.pane_count(source) < 2 {
            return Err(Error::conflict("The pane is already in its own tab."));
        }
        limits.check(0, self.windows().len() + 1, 1, 0)?;
        let edit = LayoutEdit {
            layout: LayoutNode::leaf(block.target()),
            panes: Vec::new(),
            placement: LayoutPlacement::Window {
                label: block.label.clone(),
            },
            focus: true,
        };
        let tree = self.client.edit_layout(edit).await?;
        self.apply(tree, Vec::new())?;
        Ok(json!({"window_id": self.active_window_id(), "revision": self.ids.revision}))
    }

    async fn move_block(&mut self, p: &Value, detach: bool) -> Result<Value> {
        let target = self.block(required(p, "block_id")?)?.target();
        let placement = if detach {
            LayoutPlacement::Detached
        } else {
            self.placement(required(p, "anchor_block_id")?, p, false)?
        };
        let edit = LayoutEdit {
            layout: LayoutNode::leaf(target),
            panes: Vec::new(),
            placement,
            focus: !detach,
        };
        let before = self.split_ids();
        let tree = self.client.edit_layout(edit).await?;
        self.apply(tree, Vec::new())?;
        let after = self.split_ids();
        let mut result = json!({"revision":self.ids.revision});
        if !detach {
            if let Some(id) = after.iter().find(|i| !before.contains(i)) {
                result["created_split_id"] = json!(id);
            }
            if let Some(id) = before.iter().find(|i| !after.contains(i)) {
                result["removed_split_id"] = json!(id);
            }
        }
        Ok(result)
    }

    async fn navigate(&mut self, method: &str, p: &Value) -> Result<()> {
        let next = method.contains("next");
        let wrap = flag(p, "wrap", false)?;
        let ws = &self.tree.workspace;
        if method.ends_with("_window") {
            let windows = self.windows();
            let idx = windows
                .iter()
                .position(|l| Some(self.ids.windows[&l.id].id.as_str()) == self.active_window_id())
                .unwrap_or(0);
            if let Some(i) = step(idx, windows.len(), next, wrap) {
                let (link, _) = self.window(&self.ids.windows[&windows[i].id].id)?;
                self.client.select_window(link.number).await?;
            }
            return Ok(());
        }
        let active = self.active_block()?;
        let w = ws
            .active_window()
            .ok_or_else(|| Error::missing("no active window"))?;
        let target = if method.ends_with("_pane") {
            let leaves = w.leaves();
            let idx = leaves
                .iter()
                .position(|n| n == &active.name)
                .unwrap_or_default();
            step(idx, leaves.len(), next, wrap).map(|i| leaves[i].clone())
        } else {
            let side: Side = serde_json::from_value(p["direction"].clone())?;
            let rects = w
                .root
                .as_ref()
                .expect("active pane")
                .compute_rects(Rect::new(0, 0, 10000, 10000));
            let panes: Vec<_> = rects.into_iter().map(|(n, r)| (n, r, false)).collect();
            let edge = panes
                .iter()
                .find(|(n, ..)| n == &active.name)
                .is_none_or(|(_, r, _)| match side {
                    Side::Left => r.x == 0,
                    Side::Up => r.y == 0,
                    Side::Right => r.x + r.width == 10000,
                    Side::Down => r.y + r.height == 10000,
                });
            if edge && !wrap {
                None
            } else {
                find_directional(&panes, &active.name, side, &w.focus_history)
            }
        };
        if let Some(b) = target.and_then(|name| self.ids.blocks.get(&name)) {
            self.client.focus(&b.target()).await?;
        }
        Ok(())
    }

    async fn window_edit(&mut self, method: &str, p: &Value) -> Result<()> {
        let wid = required(p, "window_id")?;
        let selected = self.window(wid)?.0.number;
        let link = self
            .windows()
            .into_iter()
            .find(|l| self.ids.windows[&l.id].id == wid)
            .ok_or_else(|| Error::missing("window not found"))?;
        let index = link.number;
        match method {
            "session.set_window_label" => {
                let name = label(p, "label", "")?;
                self.client.rename_window(Some(index), &name).await?;
                if let Some(s) = self.ids.stacks.get_mut(wid) {
                    s.label = name
                }
            }
            "session.focus_window" => self.client.select_window(selected).await?,
            "session.close_window" => self.close_window(wid).await?,
            "session.move_window" => {
                if p["before_window_id"] == wid {
                    return Err(Error::bad(
                        "before_window_id must identify a different window",
                    ));
                }
                let before = p["before_window_id"]
                    .as_str()
                    .map(|w| {
                        self.windows()
                            .into_iter()
                            .find(|l| self.ids.windows[&l.id].id == w)
                            .map(|l| l.id)
                            .ok_or_else(|| Error::missing("window not found"))
                    })
                    .transpose()?;
                let op = SessionRequest::Order {
                    link: link.id,
                    before,
                };
                self.client.call_ok("Order", Request::Session(op)).await?;
            }
            _ => return Err(Error::method(method)),
        }
        Ok(())
    }

    async fn zoom_block(&mut self, p: &Value) -> Result<Value> {
        let window = p["window_id"].as_str();
        let block = match (window, p["block_id"].as_str()) {
            (Some(_), Some(_)) => {
                return Err(Error::bad("block_id and window_id are mutually exclusive"));
            }
            (Some(wid), None) => self
                .visible_focus(wid)
                .and_then(|w| w.focused.as_ref())
                .and_then(|name| self.ids.blocks.get(name))
                .ok_or_else(|| Error::missing("window or focused block not found"))?,
            (None, Some(id)) => self.block(id)?,
            (None, None) => self.active_block()?,
        };
        let id = block.id.clone();
        let target = block.target();
        let name = block.name.clone();
        let link = self.link_for(&name)?;
        let on = p
            .get("zoom")
            .filter(|v| !v.is_null())
            .map(|_| flag(p, "zoom", false))
            .transpose()?;
        if window.is_some() {
            let request = Request::Pane(PaneRequest::ZoomWindow { pane: target, on });
            self.client.call_ok("ZoomWindow", request).await?;
        } else {
            if self.active_block().ok().is_none_or(|b| b.id != id) {
                self.client.focus(&target).await?;
                self.show_layer(link);
                self.refresh().await?;
            }
            self.client.zoom(Some(&target), on).await?;
        }
        self.refresh().await?;
        let zoomed = self.tree.workspace.zoomed_at(Some(&name));
        Ok(json!({"block_id":id,"zoomed":zoomed,"revision":self.ids.revision}))
    }

    pub async fn edit(&mut self, method: &str, p: &Value) -> Result<Value> {
        let mut response = json!({});
        match method {
            "session.focus_next_window"
            | "session.focus_previous_window"
            | "session.focus_direction"
            | "session.focus_next_pane"
            | "session.focus_previous_pane" => self.navigate(method, p).await?,
            "session.move_window"
            | "session.close_window"
            | "session.focus_window"
            | "session.set_window_label" => self.window_edit(method, p).await?,
            "session.set_label" => {
                let name = label(p, "label", "")?;
                if name.is_empty() {
                    return Err(Error::bad("label is required"));
                }
                self.client.rename_session(&name).await?;
            }
            "session.set_block_label" => {
                let next = label(p, "label", "shell")?;
                let block = self.block_mut(required(p, "block_id")?)?;
                if block.label != next {
                    block.label = next;
                    self.ids.revision += 1;
                }
            }
            "session.focus_block" => {
                let b = self.block(required(p, "block_id")?)?;
                let target = b.target();
                let link = self.link_for(&b.name)?;
                let hidden = self.visible_focus(&self.ids.windows[&link].id).is_none();
                self.client.focus(&target).await?;
                self.show_layer(link);
                if hidden && !self.refresh().await? {
                    self.ids.revision += 1;
                }
            }
            "session.zoom_block" => return self.zoom_block(p).await,
            "session.swap_blocks" => {
                let a = self.block(required(p, "block_id")?)?.target();
                let b = self.block(required(p, "other_block_id")?)?.target();
                if a == b {
                    return Err(Error::bad("block_id and other_block_id must differ"));
                }
                let request = Request::Pane(PaneRequest::SwapBlocks { a, b });
                self.client.call_ok("SwapBlocks", request).await?;
            }
            "session.resize_pane" => {
                let before = self.block(required(p, "before_block_id")?)?.target();
                let after = self.block(required(p, "after_block_id")?)?.target();
                let (direction, ratio) = layout::border(p)?;
                if p["ratio"].is_null() {
                    return Err(Error::bad("ratio is required"));
                }
                let req = SessionRequest::SetBorder {
                    before,
                    after,
                    direction,
                    ratio,
                    reverse: false,
                };
                self.client.call_ok("Resize", Request::Session(req)).await?;
            }
            "session.move_block" | "session.detach_block" => {
                return self.move_block(p, method == "session.detach_block").await;
            }
            "block.close" => {
                let id = required(p, "block_id")?;
                let target = self.block(id)?.target();
                self.client.kill(&target).await?;
                response["block_id"] = json!(id);
            }
            _ => return Err(Error::method(method)),
        }
        self.refresh().await?;
        response["revision"] = json!(self.ids.revision);
        Ok(response)
    }
}

fn step(index: usize, len: usize, next: bool, wrap: bool) -> Option<usize> {
    if len < 2 || (!wrap && ((next && index + 1 == len) || (!next && index == 0))) {
        None
    } else {
        Some(wrap_step(index, len, next))
    }
}

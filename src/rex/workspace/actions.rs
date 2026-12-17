//! Workspace edits for both user interfaces. Resolve targets at the time
//! the user invokes a command, before a focus change or async confirmation.
use super::{Board, Command, Connect, Divider, Endpoint, Identity, split, window};
use serde_json::json;

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Target<'a> {
    Session,
    Window(&'a str),
    Pane(&'a str),
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Edit<'a> {
    NewWindow(&'a str),
    NewLayer,
    Float(&'a str),
    Minimize(&'a str),
    Restore(&'a str),
    Bounds(&'a str, [f32; 4]),
    Stack(&'a str, bool),
    Split(&'a str, bool),
    Zoom(&'a str),
    FocusWindow(&'a str),
    FocusPane(&'a str),
    Swap(&'a str, &'a str),
    BreakPane(&'a str, &'a str),
    MoveWindow(&'a str, Option<&'a str>),
    NextWindow,
    PreviousWindow,
    NextPane,
    PreviousPane,
    Direction(&'a str),
    TakeSize(&'a str),
    ReleaseSize,
    Resize(&'a Divider, f32),
    Rename(Target<'a>, &'a str),
    Close(Target<'a>),
}

impl Board {
    /// Find the nearest edge that can grow the focused pane toward
    /// this side. Splits are recorded in postorder, innermost first.
    pub fn border(&self, side: crate::layout::tree::Side) -> Option<&Divider> {
        use crate::layout::tree::Side::*;
        let horizontal = matches!(side, Left | Right);
        let before = matches!(side, Right | Down);
        self.dividers
            .iter()
            .find(|d| d.horizontal == horizontal && d.focused_before == Some(before))
    }

    /// Follow the tiled layout's leaf order, skipping all floating layers.
    /// Swapping into a hidden position would be surprising while zoomed.
    pub fn swap_pane(&self, next: bool) -> Option<Edit<'_>> {
        if self.zoomed {
            return None;
        }
        let mut tiles = self.panes.iter().filter(|p| p.layer.is_none());
        let len = tiles.clone().count();
        if len < 2 {
            return None;
        }
        let current = tiles.clone().position(|p| p.focused)?;
        let other = crate::layout::wrap_step(current, len, next);
        Some(Edit::Swap(
            &self.focused()?.item.id,
            &tiles.nth(other)?.item.id,
        ))
    }

    /// Convert the one-based destination shown by both clients to the
    /// stable ID that will follow this window after removing it.
    pub fn move_window(&self, slot: usize) -> Option<Edit<'_>> {
        let from = self.windows.iter().position(|w| w.id == self.active)?;
        let to = slot.checked_sub(1)?;
        if from == to || to >= self.windows.len() {
            return None;
        }
        let before = self.windows.get(to + usize::from(from < to));
        Some(Edit::MoveWindow(
            &self.active,
            before.map(|w| w.id.as_str()),
        ))
    }

    pub fn shift_window(&self, right: bool) -> Option<Edit<'_>> {
        let from = self.windows.iter().position(|w| w.id == self.active)?;
        self.move_window(if right { from + 2 } else { from })
    }
}

impl super::Layer {
    /// Apply the total travel from the drag origin, in fractions of the
    /// surface. Keep the bottom-right handle reachable and avoid snapping
    /// a small layer created by a different client to a larger minimum.
    pub fn drag(&self, delta: [f32; 2], resize: bool) -> [f32; 4] {
        let mut rect = self.rect;
        for (axis, d) in delta.into_iter().enumerate() {
            if !d.is_finite() {
                continue;
            }
            let length = rect[axis + 2].min(1.);
            if resize {
                let limit = (1. - rect[axis]).max(0.);
                rect[axis + 2] = (length + d).clamp(length.min(0.15).min(limit), limit);
            } else {
                rect[axis] = (rect[axis] + d).clamp(0., 1. - length);
            }
        }
        rect
    }
}

impl Edit<'_> {
    pub fn command(self, session: &str) -> Command {
        use Edit::*;
        use Target::*;
        let (method, payload) = match self {
            NewWindow(label) => ("session.new_window", window(label)),
            NewLayer => (
                "session.new_layer",
                json!({"bounds":[0.12,0.12,0.76,0.76],"focus":true,"layout":window("")["layout"]}),
            ),
            Float(id) => (
                "session.float_block",
                json!({"bounds":[0.12,0.12,0.76,0.76],"block_id":id}),
            ),
            Minimize(id) => (
                "session.set_layer_state",
                json!({"layer_id":id,"state":"minimized"}),
            ),
            Restore(id) => (
                "session.set_layer_state",
                json!({"layer_id":id,"state":"normal","focus":true}),
            ),
            Bounds(id, rect) => {
                // A valid f32 rectangle flush with the edge can sum to
                // slightly over one when each coordinate is widened.
                let [x, y, w, h] = rect.map(f64::from);
                (
                    "session.resize_layer",
                    json!({"layer_id":id,"bounds":[x,y,w.min(1.-x),h.min(1.-y)]}),
                )
            }
            Stack(id, front) => (
                if front {
                    "session.raise_layer"
                } else {
                    "session.lower_layer"
                },
                json!({"layer_id":id}),
            ),
            Split(id, vertical) => ("session.new_split", split(id, vertical)),
            Zoom(id) => ("session.zoom_block", json!({"block_id":id})),
            FocusWindow(id) => ("session.focus_window", json!({"window_id":id})),
            FocusPane(id) => ("session.focus_block", json!({"block_id":id})),
            Swap(id, other) => (
                "session.swap_blocks",
                json!({"block_id":id,"other_block_id":other}),
            ),
            BreakPane(window, block) => (
                "session.mpx_break_pane",
                json!({"window_id":window,"block_id":block}),
            ),
            MoveWindow(id, before) => {
                let mut p = json!({"window_id":id});
                if let Some(before) = before {
                    p["before_window_id"] = json!(before);
                }
                ("session.move_window", p)
            }
            NextWindow => ("session.focus_next_window", json!({"wrap":true})),
            PreviousWindow => ("session.focus_previous_window", json!({"wrap":true})),
            NextPane => ("session.focus_next_pane", json!({"wrap":true})),
            PreviousPane => ("session.focus_previous_pane", json!({"wrap":true})),
            Direction(direction) => (
                "session.focus_direction",
                json!({"direction":direction,"wrap":true}),
            ),
            TakeSize(id) => ("session.own_block", json!({"mode":"take","block_ids":[id]})),
            ReleaseSize => ("session.disown_block", json!({})),
            Resize(d, ratio) => (
                "session.resize_pane",
                json!({"before_block_id":d.before,"after_block_id":d.after,
                "direction":if d.horizontal{"horizontal"}else{"vertical"},"ratio":ratio.clamp(0.02,0.98)}),
            ),
            Rename(Session, label) => ("session.set_label", json!({"label":label})),
            Rename(Window(w), label) => (
                "session.set_window_label",
                json!({"window_id":w,"label":label}),
            ),
            Rename(Pane(b), label) => (
                "session.set_block_label",
                json!({"block_id":b,"label":label}),
            ),
            Close(Pane(b)) => ("block.close", json!({"block_id":b,"undoable":true})),
            Close(Window(w)) => (
                "session.close_window",
                json!({"window_id":w,"undoable":true}),
            ),
            Close(Session) => ("session.destroy", json!({"undoable":true})),
        };
        Command::Request {
            session: session.into(),
            method,
            payload,
        }
    }
}

impl Connect {
    /// Browsing and reconnecting cannot start a server. A socket saved
    /// under a host label may be the local end of an SSH forward.
    pub fn for_host(
        label: &str,
        endpoints: Vec<Endpoint>,
        resume: Option<&Identity>,
        start: bool,
    ) -> Self {
        let autostart = start
            && resume.is_none()
            && (label.eq_ignore_ascii_case("local")
                || label.contains("://")
                || endpoints.iter().all(Endpoint::is_ssh));
        Self {
            endpoints,
            pin: resume.filter(|id| !id.instance.is_empty()).cloned(),
            preferred: None,
            autostart,
        }
    }
}

impl Divider {
    /// The line separating children, with zero thickness on the split axis.
    pub fn line(&self, ratio: f32) -> [f32; 4] {
        let [x, y, w, h] = self.rect;
        if self.horizontal {
            [x + ratio * w, y, 0., h]
        } else {
            [x, y + ratio * h, w, 0.]
        }
    }

    /// Grow toward the selected edge by a fraction of the full viewport.
    /// A repeated key can use the last requested ratio while it awaits
    /// the server's layout over a slow connection.
    pub fn grow(&self, from: f32, amount: f32) -> f32 {
        let delta = if self.focused_before == Some(true) {
            amount
        } else {
            -amount
        };
        let [x, y, ..] = self.line(from);
        self.ratio_at(x + delta, y + delta)
    }

    /// Project a pointer position in the whole workspace onto this split.
    /// For nested panes only the split's own rectangle counts.
    pub fn ratio_at(&self, x: f32, y: f32) -> f32 {
        let [left, top, width, height] = self.rect;
        let ratio = if self.horizontal {
            (x - left) / width
        } else {
            (y - top) / height
        };
        if ratio.is_finite() {
            ratio.clamp(0.02, 0.98)
        } else {
            self.ratio
        }
    }
}

/// Only actions confined to the connected server are available to another
/// client. A request cannot open a host, run local code or read a clipboard.
pub fn client_actions() -> serde_json::Value {
    json!([
        {"name":"pane.split","kind":"client","title":"Split pane","args":{"type":"object","properties":{"direction":{"type":"string","enum":["left","right","up","down"]}}}},
        {"name":"pane.zoom","kind":"client","title":"Toggle zoom"},
        {"name":"pane.move_to_new_tab","kind":"client","title":"Move pane to new tab"},
        {"name":"pane.focus","kind":"client","title":"Focus pane"},
        {"name":"client.tab.new","kind":"client","title":"New window"},
        {"name":"client.tab.next","kind":"client","title":"Next window"},
        {"name":"client.tab.previous","kind":"client","title":"Previous window"},
        {"name":"client.tab.goto","kind":"client","title":"Select window","args":{"type":"object","properties":{"index":{"type":"integer","minimum":1}},"required":["index"]}}
    ])
}

impl super::Board {
    pub fn perform(&self, p: &serde_json::Value) -> super::Result<Command> {
        use super::{Error, required};
        let sid = &self.identity.session;
        if sid.is_empty() || (!p["session_id"].is_null() && p["session_id"] != *sid) {
            return Err(Error::conflict("requested session is not selected"));
        }
        let target = if let Some(id) = p["block_id"].as_str() {
            Some(
                self.panes
                    .iter()
                    .find(|pane| pane.item.id == id)
                    .ok_or_else(|| Error::missing("pane is no longer visible"))?,
            )
        } else {
            self.focused()
        };
        let block = || {
            target
                .map(|pane| pane.item.id.as_str())
                .ok_or_else(|| Error::missing("no selected pane"))
        };
        let args = &p["args"];
        let edit = match required(p, "action")? {
            "pane.split" => {
                let (vertical, before) = match args["direction"].as_str().unwrap_or("right") {
                    "right" => (false, false),
                    "left" => (false, true),
                    "up" | "above" => (true, true),
                    "down" | "below" => (true, false),
                    _ => return Err(Error::bad("invalid split direction")),
                };
                let mut request = Edit::Split(block()?, vertical).command(sid);
                if before && let Command::Request { payload, .. } = &mut request {
                    payload["side"] = json!("before")
                }
                return Ok(request);
            }
            "pane.zoom" => Edit::Zoom(block()?),
            "pane.move_to_new_tab" => Edit::BreakPane(&self.active, block()?),
            "pane.focus" => match args["direction"].as_str() {
                Some(direction @ ("left" | "right" | "up" | "down")) => Edit::Direction(direction),
                Some(_) => return Err(Error::bad("invalid focus direction")),
                None => Edit::FocusPane(block()?),
            },
            "client.tab.new" => Edit::NewWindow(""),
            "client.tab.next" => Edit::NextWindow,
            "client.tab.previous" => Edit::PreviousWindow,
            "client.tab.goto" => {
                let w = args["index"]
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok()?.checked_sub(1))
                    .and_then(|n| self.windows.get(n))
                    .ok_or_else(|| Error::bad("invalid tab index"))?;
                Edit::FocusWindow(&w.id)
            }
            _ => return Err(Error::missing("client action not available")),
        };
        Ok(edit.command(sid))
    }
}

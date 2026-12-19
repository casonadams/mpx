//! A validated client view. All coordinates are relative to the terminal
//! area, never absolute screen positions supplied by the remote host.
use super::{Error, Result, required};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
mod catalog;
pub use catalog::Overview;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
}

/// Navigation metadata includes inactive tabs, zoomed-out siblings and
/// minimized layers. Merely listing them must never subscribe or resize.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Location {
    pub window: String,
    pub item: Item,
}

/// A reconnect is never a new selection, even across a server restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub host: String,
    pub instance: String,
    pub session: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    pub display: Option<crate::protocol::DisplayPane>,
    pub item: Item,
    pub rect: [f32; 4],
    pub focused: bool,
    pub owner: Option<String>,
    /// Index in Board::layers, or None for the tiled background.
    pub layer: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: String,
    pub label: String,
    pub rect: [f32; 4],
    pub minimized: bool,
    pub zoomed: bool,
    pub focused: bool,
}

pub(crate) enum Visibility<'a> {
    Hidden,
    All,
    Zoom(&'a str),
}

/// Zooming the tiled layout leaves floating layers visible over it. A
/// zoomed floating pane covers everything, including a prior tiled zoom.
pub(crate) fn visibility<'a>(window: &'a Value, layer: &Value) -> Visibility<'a> {
    if layer["state"] == "minimized" || layer["layout"].is_null() {
        return Visibility::Hidden;
    }
    let Some(zoom) = window["zoomed_block_id"].as_str() else {
        return Visibility::All;
    };
    if window["tiled_zoomed_block_id"] == zoom && layer["kind"] == "floating" {
        Visibility::All
    } else {
        Visibility::Zoom(zoom)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub layer: Option<usize>,
    pub id: String,
    pub before: String,
    pub after: String,
    /// The focused pane's side when it descends from this split. Do not
    /// infer ancestry from geometry, as floating layers can overlap.
    pub focused_before: Option<bool>,
    pub horizontal: bool,
    pub rect: [f32; 4],
    pub ratio: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    /// Read-only navigation hints. Only the selected view authorizes edits.
    pub catalog: std::sync::Arc<std::collections::BTreeMap<String, Overview>>,
    pub activity: String,
    pub notice: Option<super::Notice>,
    pub foreground: std::collections::BTreeMap<String, super::Foreground>,
    pub reports: std::collections::BTreeMap<String, super::Report>,
    pub locations: Vec<Location>,
    pub shortcuts: std::sync::Arc<super::Shortcuts>,
    pub identity: Identity,
    /// The connected local socket, verified against this server's listeners.
    pub local_listener: Option<super::Endpoint>,
    pub server_balances_splits: bool,
    pub client: String,
    pub sessions: Vec<Item>,
    pub windows: Vec<Item>,
    pub active: String,
    pub zoomed: bool,
    pub panes: Vec<Pane>,
    pub layers: Vec<Layer>,
    pub dividers: Vec<Divider>,
    pub revision: u64,
}

fn identifier(row: &Value, key: &str) -> Result<String> {
    let id = required(row, key)?;
    if id.len() > 256 || id.contains(char::is_control) {
        return Err(Error::bad("invalid identifier"));
    }
    Ok(id.into())
}

fn item(row: &Value, key: &str) -> Result<Item> {
    let id = identifier(row, key)?;
    let label = row["label"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or(&id)
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect();
    Ok(Item { id, label })
}

fn items(data: &Value, key: &str) -> Result<Vec<Item>> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for row in data.as_array().into_iter().flatten() {
        let entry = item(row, key)?;
        if !seen.insert(entry.id.clone()) || result.len() >= 4096 {
            return Err(Error::bad("invalid workspace list"));
        }
        result.push(entry);
    }
    Ok(result)
}

fn bounds(node: &Value, key: &str) -> Result<[f32; 4]> {
    let rect: [f32; 4] = serde_json::from_value(node[key].clone())?;
    if !rect.iter().all(|n| (0.0..=1.0001).contains(n))
        || rect[2] <= 0.
        || rect[3] <= 0.
        || rect[0] + rect[2] > 1.0001
        || rect[1] + rect[3] > 1.0001
    {
        return Err(Error::bad("invalid pane bounds"));
    }
    Ok(rect)
}

impl Identity {
    pub(super) fn from_status(status: &Value) -> Result<Self> {
        Ok(Self {
            host: identifier(status, "host_id")?,
            instance: identifier(status, "instance_id")?,
            session: String::new(),
        })
    }

    pub fn same_server(&self, other: &Self) -> bool {
        !self.instance.is_empty() && self.host == other.host && self.instance == other.instance
    }
}

impl Board {
    pub(super) fn listing(status: &Value, list: &Value) -> Result<Self> {
        Ok(Self {
            identity: Identity::from_status(status)?,
            sessions: items(&list["sessions"], "session_id")?,
            ..Self::default()
        })
    }

    pub fn bootstrap(reply: &Value, pin: Option<&Identity>) -> Result<Self> {
        let mut board = Self::listing(&reply["server_status"], &reply["attach_all"])?;
        board.client = identifier(reply, "client_id")?;
        if let Some(view) = reply["selected_session"].get("view") {
            board = board.with_view(view)?
        }
        if let Some(pin) = pin
            && (!pin.same_server(&board.identity)
                || (!pin.session.is_empty() && pin.session != board.identity.session))
        {
            return Err(Error::conflict(
                "the host or session changed, select it again",
            ));
        }
        Ok(board)
    }

    pub fn focused(&self) -> Option<&Pane> {
        self.panes.iter().find(|p| p.focused)
    }
    pub fn selected(&self) -> Option<&Item> {
        self.sessions.iter().find(|s| s.id == self.identity.session)
    }

    pub fn with_view(&self, view: &Value) -> Result<Self> {
        let mut result = Self {
            catalog: self.catalog.clone(),
            identity: Identity {
                host: self.identity.host.clone(),
                instance: self.identity.instance.clone(),
                session: identifier(view, "session_id")?,
            },
            shortcuts: self.shortcuts.clone(),
            local_listener: self.local_listener.clone(),
            server_balances_splits: view["mpx_balanced_splits"] == true,
            client: self.client.clone(),
            sessions: self.sessions.clone(),
            windows: items(&view["windows"], "window_id")?,
            active: view["active_window_id"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            revision: view["revision"].as_u64().unwrap_or(0),
            ..Self::default()
        };
        if let Some(row) = result
            .sessions
            .iter_mut()
            .find(|e| e.id == result.identity.session)
        {
            *row = item(view, "session_id")?;
        }
        if result.windows.is_empty() {
            return Ok(result);
        }
        let mut listed = HashSet::new();
        for (entry, window) in result
            .windows
            .iter()
            .zip(view["windows"].as_array().into_iter().flatten())
        {
            for layer in window["layers"].as_array().into_iter().flatten() {
                for block in layer["blocks"].as_array().into_iter().flatten() {
                    let item = item(block, "block_id")?;
                    if !listed.insert(item.id.clone()) || listed.len() > 4096 {
                        return Err(Error::bad("invalid session pane list"));
                    }
                    result.locations.push(Location {
                        window: entry.id.clone(),
                        item,
                    });
                }
            }
        }
        let window = view["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|w| w["window_id"] == result.active)
            .ok_or_else(|| Error::bad("missing active window"))?;
        let focused = window["focused_block_id"].as_str().unwrap_or_default();
        let zoom = window["zoomed_block_id"].as_str();
        result.zoomed = zoom.is_some();
        let mut seen = HashSet::new();
        let mut layer_ids = HashSet::new();
        for layer in window["layers"].as_array().into_iter().flatten() {
            let floating = layer["kind"] == "floating";
            let blocks: HashMap<_, _> = layer["blocks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|b| Some((b["block_id"].as_str()?, b)))
                .collect();
            if floating {
                let id = identifier(layer, "layer_id")?;
                if !layer_ids.insert(id.clone()) || layer_ids.len() > 128 {
                    return Err(Error::bad("invalid floating layer set"));
                }
                let label = layer["blocks"]
                    .get(0)
                    .map(|b| item(b, "block_id"))
                    .transpose()?
                    .map(|b| b.label)
                    .unwrap_or_else(|| "Pane".into());
                result.layers.push(Layer {
                    id,
                    label,
                    rect: if layer["layout"].is_null() {
                        [0., 0., 1., 1.]
                    } else {
                        bounds(&layer["layout"], "rect")?
                    },
                    zoomed: zoom.is_some_and(|id| blocks.contains_key(id)),
                    minimized: layer["state"] == "minimized",
                    focused: blocks.contains_key(focused),
                });
            }
            {
                let zoom = match visibility(window, layer) {
                    Visibility::Hidden => continue,
                    Visibility::All => None,
                    Visibility::Zoom(id) => Some(id),
                };
                let start = result.panes.len();
                let edge = result.dividers.len();
                result.walk(&layer["layout"], &blocks, focused, zoom, 0)?;
                if floating {
                    let level = result.layers.len().checked_sub(1);
                    for p in &mut result.panes[start..] {
                        p.layer = level;
                    }
                    for d in &mut result.dividers[edge..] {
                        d.layer = level;
                    }
                }
            }
        }
        if result.panes.iter().any(|p| !seen.insert(&p.item.id)) || result.panes.len() > 128 {
            return Err(Error::bad("invalid pane set"));
        }
        Ok(result)
    }

    fn walk(
        &mut self,
        node: &Value,
        blocks: &HashMap<&str, &Value>,
        focused: &str,
        zoom: Option<&str>,
        depth: u8,
    ) -> Result<String> {
        if depth > 48 {
            return Err(Error::bad("layout too deep"));
        }
        let rect = bounds(node, "rect")?;
        if let Some(s) = node.get("split") {
            let horizontal = match required(s, "direction")? {
                "horizontal" => true,
                "vertical" => false,
                _ => return Err(Error::bad("invalid split orientation")),
            };
            let ratio = s["ratio"].as_f64().unwrap_or_default() as f32;
            if !(ratio > 0. && ratio < 1.) {
                return Err(Error::bad("invalid split ratio"));
            }
            let start = self.panes.len();
            let before = self.walk(&s["before"], blocks, focused, zoom, depth + 1)?;
            let middle = self.panes.len();
            let after = self.walk(&s["after"], blocks, focused, zoom, depth + 1)?;
            if zoom.is_none() {
                self.dividers.push(Divider {
                    layer: None,
                    id: identifier(s, "split_id")?,
                    before: before.clone(),
                    after,
                    focused_before: self.panes[start..]
                        .iter()
                        .position(|p| p.focused)
                        .map(|i| start + i < middle),
                    horizontal,
                    rect,
                    ratio,
                });
            }
            return Ok(before);
        }
        let id = required(node, "block_id")?;
        let b = blocks.get(id).ok_or_else(|| Error::bad("missing block"))?;
        if zoom.is_none_or(|v| v == id) {
            self.panes.push(Pane {
                display: (b["flavor"] == crate::rex::onboarding::FLAVOR)
                    .then_some(crate::protocol::DisplayPane::Welcome),
                item: item(b, "block_id")?,
                owner: b["owner"].as_str().map(String::from),
                focused: id == focused,
                layer: None,
                rect: if zoom.is_some() {
                    [0., 0., 1., 1.]
                } else {
                    rect
                },
            });
        }
        Ok(id.into())
    }

    pub(super) fn update_sessions(&mut self, result: &Value) -> Result<()> {
        self.sessions = items(&result["sessions"], "session_id")?;
        if !self.catalog.is_empty() {
            let ids = self.sessions.iter().map(|s| &s.id).collect::<HashSet<_>>();
            if self.catalog.keys().any(|id| !ids.contains(id)) {
                std::sync::Arc::make_mut(&mut self.catalog).retain(|id, _| ids.contains(id));
            }
        }
        if self.selected().is_none() {
            self.identity.session.clear();
            self.windows.clear();
            self.locations.clear();
            self.activity.clear();
            self.notice = None;
            self.foreground.clear();
            self.reports.clear();
            self.active.clear();
            self.panes.clear();
            self.layers.clear();
            self.dividers.clear();
            self.zoomed = false;
            self.revision = 0;
        }
        Ok(())
    }

    /// After queuing a pointer focus, target the next edit immediately.
    /// The next server view replaces this preview, including layer order.
    pub fn preview_focus(&mut self, id: &str) {
        let Some(target) = self.panes.iter().find(|p| p.item.id == id) else {
            return;
        };
        let layer = target.layer;
        for pane in &mut self.panes {
            pane.focused = pane.item.id == id;
        }
        for (index, item) in self.layers.iter_mut().enumerate() {
            item.focused = layer == Some(index);
        }
        // Each postorder divider represents its subtree by its first
        // leaf. Walk the focused branch up, clearing all other branches.
        let mut child = id;
        for divider in &mut self.dividers {
            divider.focused_before = if child == divider.before {
                Some(true)
            } else if child == divider.after {
                child = &divider.before;
                Some(false)
            } else {
                None
            };
        }
    }
}

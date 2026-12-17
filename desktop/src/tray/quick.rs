//! Quick Terminal is an opt-in second viewer. Hiding it preserves its
//! attachment, scroll position and any unsubmitted input.
use super::*;
use nsh_core::desktop::{Display, DisplayId, WindowMode, WindowPlacement, WindowPosition};
use serde::{Deserialize, Serialize};

pub(crate) const QUICK: &str = "Quick Terminal";
pub(super) const ID: &str = "quick-terminal";

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickEdge {
    #[default]
    Free,
    Top,
    Left,
    Bottom,
    Right,
}

/// Percentages of the usable display, in logical points. Free windows
/// keep the ordinary system placement and can be resized by hand.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickWindow {
    pub edge: QuickEdge,
    pub primary: bool,
    pub width: u8,
    pub height: u8,
}

impl Default for QuickWindow {
    fn default() -> Self {
        Self {
            edge: QuickEdge::Free,
            primary: false,
            width: 75,
            height: 45,
        }
    }
}

impl QuickWindow {
    pub fn placement(
        self,
        displays: &[Display],
        active: Option<DisplayId>,
    ) -> Option<WindowPlacement> {
        use QuickEdge::*;
        if self.edge == Free {
            return None;
        }
        let area = displays
            .iter()
            .find(|d| !self.primary && Some(d.id) == active)
            .or_else(|| displays.iter().find(|d| d.primary))
            .or_else(|| displays.first())?
            .visible_bounds;
        let w = area.size.width.0;
        let h = area.size.height.0;
        if !(w.is_finite() && h.is_finite() && w > 0. && h > 0.) {
            return None;
        }
        let extent = |length: f32, percent: u8, min: f32| {
            (length * f32::from(percent.clamp(20, 100)) / 100.)
                .round()
                .max(min)
                .min(length)
        };
        let width = extent(w, self.width, 360.);
        let height = extent(h, self.height, 200.);
        let x = match self.edge {
            Left => 0.,
            Right => w - width,
            _ => ((w - width) * 0.5).floor(),
        };
        let y = match self.edge {
            Top => 0.,
            Bottom => h - height,
            _ => ((h - height) * 0.5).floor(),
        };
        let origin = point(area.origin.x + px(x), area.origin.y + px(y));
        Some(WindowPlacement::new(
            WindowMode::Normal,
            Bounds::new(origin, size(px(width), px(height))),
        ))
    }
}

pub(crate) fn is_quick() -> bool {
    desktop::current_window().id() == ID
}

impl App {
    pub(crate) fn quick_window(self) -> QuickWindow {
        self.preferences.with(|p| p.quick_window)
    }

    pub(crate) fn adjust_quick(self, edit: impl FnOnce(&mut QuickWindow)) {
        self.save(|p| edit(&mut p.quick_window));
    }

    pub(crate) fn toggle_quick(self) {
        use nsh_core::desktop::{WindowAttributes, WindowKind, Workspaces};
        let active = self.windows.last().and_then(|w| w.state()?.display);
        let placement = self.quick_window().placement(&desktop::displays(), active);
        if let Some(window) = self
            .windows
            .viewers
            .with_untracked(|v| v.iter().find(|w| w.id() == ID).cloned())
        {
            if window.state().is_some_and(|s| s.visible && s.focused) {
                window.hide();
            } else {
                if let Some(place) = placement {
                    window.set_placement(place);
                }
                window.focus();
            }
            return;
        }
        let mut attrs = WindowAttributes::default();
        attrs.activate = Some(true);
        attrs.workspaces = Some(Workspaces::All);
        let quick = self
            .viewer(ID.into())
            .kind(WindowKind::Panel)
            .attributes(attrs);
        let quick = if let Some(place) = placement {
            quick
                .default_size(place.bounds.size)
                .default_position(WindowPosition::At(place.bounds.origin))
        } else {
            quick
                .default_size(size(px(940.), px(440.)))
                .restore_bounds(true)
        };
        if let Some(window) = desktop::open_window(quick) {
            if let Some(place) = placement {
                window.set_placement(place);
            }
            window.focus();
        } else {
            self.notice.set("Could not open Quick Terminal.".into());
        }
    }

    pub(crate) fn quick_host(self) -> String {
        self.preferences.with(|p| {
            if p.quick_host.is_empty() {
                "Local".into()
            } else {
                p.quick_host.clone()
            }
        })
    }
    pub(crate) fn choose_quick_host(self, host: String) {
        self.save(|p| p.quick_host = host);
    }

    pub(crate) fn keep_quick_open(self) -> bool {
        self.preferences.with(|p| p.keep_quick_open)
    }

    pub(crate) fn toggle_quick_blur(self) {
        self.save(|p| p.keep_quick_open = !p.keep_quick_open);
    }

    pub(crate) fn saved_quick_key(self) -> String {
        self.preferences.with(|p| p.quick_shortcut.clone())
    }

    pub(crate) fn quick_label(self) -> String {
        let Some(key) = self.quick_key.get() else {
            return "Registering…".into();
        };
        nsh_core::keymap::Keystroke::parse_with(&key, apple_keys())
            .ok()
            .map(|k| k.label(os(), apple_keys()))
            .unwrap_or_else(|| "Record shortcut…".into())
    }

    pub(crate) fn clear_quick_key(self) -> Result<(), String> {
        let Some(old) = self.quick_key.get_untracked() else {
            return Err("Wait for the previous shortcut to register.".into());
        };
        if !self.save(|p| p.quick_shortcut.clear()) {
            return Err("Could not remove the global shortcut.".into());
        }
        if !old.is_empty() {
            desktop::unregister_global_shortcut(&old);
        }
        self.quick_key.set(Some(String::new()));
        Ok(())
    }

    pub(crate) fn register_quick(self, key: String) {
        let Some(old) = self.quick_key.get_untracked() else {
            return;
        };
        if old == key {
            return;
        }
        self.quick_key.set(None);
        self.root.run(move || {
            let registered = desktop::register_global_shortcut(&key, move || self.toggle_quick());
            spawn(async move {
                if !registered.await {
                    self.quick_key.set(Some(old));
                    self.notice
                        .set("Quick Terminal shortcut unavailable or already in use".into());
                    return;
                }
                if self.saved_quick_key() != key && !self.save(|p| p.quick_shortcut = key.clone()) {
                    desktop::unregister_global_shortcut(&key);
                    self.quick_key.set(Some(old));
                    return;
                }
                if !old.is_empty() {
                    desktop::unregister_global_shortcut(&old);
                }
                self.notice.set(String::new());
                self.quick_key.set(Some(key));
            });
        });
    }

    pub(crate) fn quick_notice(self) -> String {
        self.notice.with(|s| {
            if s.contains(QUICK) {
                s.clone()
            } else {
                String::new()
            }
        })
    }
}

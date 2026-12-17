//! The shared palette only describes the current server. Device actions
//! and the local UI for prompts stay with their respective front ends.
use super::{Board, Command, Dialog, Edit, Error, Result};
use crate::layout::tree::Side;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Dialog(Dialog),
    Find,
    Links,
    Run(Operation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Session,
    Window,
    Pane,
    NextWindow,
    PreviousWindow,
    Move(bool),
    Grow(Side),
    Swap(bool),
    Configured,
    Popup,
    Float,
    Minimize,
    Restore,
    Nudge(Side),
    Scale(bool),
    Center,
    Stack(bool),
    Split(bool),
    Zoom,
    TakeSize,
    Undo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub group: &'static str,
    pub name: String,
    pub action: Action,
    pub target: String,
}

impl Board {
    /// Match the group as well as the visible name. Preserve server and
    /// layout order, even for two windows with the same label.
    pub fn palette(&self, query: &str) -> Vec<Entry> {
        self.palette_rows(query, true)
    }

    /// The desktop separates commands from Go to Anything. A long list
    /// of sessions must not exhaust the command picker's result limit.
    pub fn commands(&self, query: &str) -> Vec<Entry> {
        self.palette_rows(query, false)
    }

    fn palette_rows(&self, query: &str, targets: bool) -> Vec<Entry> {
        use Action::{Dialog as Ask, Run};
        use Dialog::*;
        use Operation::*;
        let query = query.trim().to_lowercase();
        let mut rows = Vec::new();
        let mut add = |group: &'static str, name: &str, action, target: &str| {
            if rows.len() < 100
                && (query.is_empty() || format!("{group} {name}").to_lowercase().contains(&query))
            {
                rows.push(Entry {
                    group,
                    name: name.into(),
                    action,
                    target: target.into(),
                });
            }
        };
        if targets {
            for s in &self.sessions {
                add("Session", &s.label, Run(Session), &s.id)
            }
            for w in &self.windows {
                add("Window", &w.label, Run(Window), &w.id)
            }
            for p in &self.panes {
                if !p.focused {
                    add("Pane", &p.item.label, Run(Pane), &p.item.id);
                }
            }
        }
        if self.windows.len() > 1 {
            add("Action", "Next window", Run(NextWindow), "");
            add("Action", "Previous window", Run(PreviousWindow), "");
            for (right, label) in [(false, "Move window left"), (true, "Move window right")] {
                if self.shift_window(right).is_some() {
                    add("Action", label, Run(Move(right)), &self.active);
                }
            }
        }
        for (side, label) in [
            (Side::Left, "Grow pane left"),
            (Side::Right, "Grow pane right"),
            (Side::Up, "Grow pane up"),
            (Side::Down, "Grow pane down"),
        ] {
            if let Some(d) = self.border(side) {
                add("Action", label, Run(Grow(side)), &d.id);
            }
        }
        if self.selected().is_some() {
            for action in &self.shortcuts.actions {
                add("Server", &action.label, Run(Configured), &action.id)
            }
            add("Action", NewWindow.title(), Ask(NewWindow), "");
            add(
                "Action",
                RenameSession.title(),
                Ask(RenameSession),
                &self.identity.session,
            );
        }
        if !self.active.is_empty() {
            add(
                "Action",
                RenameWindow.title(),
                Ask(RenameWindow),
                &self.active,
            );
            add("Action", "New floating terminal", Run(Popup), &self.active);
            self.layer_actions(&mut add);
        }
        if let Some(p) = self.focused() {
            let id = &p.item.id;
            if self.swap_pane(true).is_some() {
                add("Action", "Swap with previous pane", Run(Swap(false)), id);
                add("Action", "Swap with next pane", Run(Swap(true)), id);
            }
            if p.layer.is_none() {
                add("Action", "Float pane", Run(Float), id);
            }
            add("Action", RenamePane.title(), Ask(RenamePane), id);
            add("Action", "Find in scrollback", Action::Find, id);
            add("Action", "Review terminal links", Action::Links, id);
            add("Action", "Split right", Run(Split(false)), id);
            add("Action", "Split below", Run(Split(true)), id);
            add("Action", "Toggle zoom", Run(Zoom), id);
            add("Action", "Fit terminal to this device", Run(TakeSize), id);
        }
        add("Action", NewSession.title(), Ask(NewSession), "");
        add("Action", "Reopen last close", Run(Undo), "");
        if let Some(p) = self.focused() {
            add("Action", ClosePane.title(), Ask(ClosePane), &p.item.id);
        }
        if !self.active.is_empty() {
            add(
                "Action",
                CloseWindow.title(),
                Ask(CloseWindow),
                &self.active,
            );
        }
        if self.selected().is_some() {
            add(
                "Action",
                EndSession.title(),
                Ask(EndSession),
                &self.identity.session,
            )
        }
        rows
    }

    fn layer_actions(&self, add: &mut impl FnMut(&'static str, &str, Action, &str)) {
        use Action::Run;
        use Operation::*;
        for (i, layer) in self.layers.iter().enumerate() {
            let id = &layer.id;
            if !layer.focused || layer.minimized {
                add("Restore", &layer.label, Run(Restore), id);
                continue;
            }
            add("Action", "Minimize floating layer", Run(Minimize), id);
            if !layer.zoomed {
                for (operation, label) in [
                    (Nudge(Side::Left), "Move floating layer left"),
                    (Nudge(Side::Right), "Move floating layer right"),
                    (Nudge(Side::Up), "Move floating layer up"),
                    (Nudge(Side::Down), "Move floating layer down"),
                    (Scale(true), "Enlarge floating layer"),
                    (Scale(false), "Shrink floating layer"),
                    (Center, "Center floating layer"),
                ] {
                    add("Action", label, Run(operation), id);
                }
                if i + 1 < self.layers.len() {
                    add("Action", "Raise floating layer", Run(Stack(true)), id);
                }
                if i > 0 {
                    add("Action", "Lower floating layer", Run(Stack(false)), id);
                }
            }
        }
    }
}

impl Operation {
    /// Resolve against the current focus at invocation. A stale relative
    /// move cannot silently affect a newly selected pane or window.
    pub fn command(self, board: &Board, target: &str) -> Result<Command> {
        use Operation::*;
        let stale = || Error::conflict("the selection changed, choose again");
        let edit = match self {
            Session => return Ok(Command::Select(target.into())),
            Window => Edit::FocusWindow(target),
            Pane => Edit::FocusPane(target),
            NextWindow => Edit::NextWindow,
            PreviousWindow => Edit::PreviousWindow,
            Move(right) if board.active == target => board.shift_window(right).ok_or_else(stale)?,
            Grow(side) => {
                let d = board
                    .border(side)
                    .filter(|d| d.id == target)
                    .ok_or_else(stale)?;
                Edit::Resize(d, d.grow(d.ratio, 0.05))
            }
            Swap(next) if board.focused().is_some_and(|p| p.item.id == target) => {
                board.swap_pane(next).ok_or_else(stale)?
            }
            Configured => return board.configured_action(target),
            Popup if board.active == target => Edit::NewLayer,
            Float => Edit::Float(target),
            Minimize => Edit::Minimize(target),
            Restore => Edit::Restore(target),
            Stack(front) => Edit::Stack(target, front),
            Nudge(_) | Scale(_) | Center => {
                let layer = board
                    .layers
                    .iter()
                    .find(|l| l.id == target && l.focused && !l.zoomed && !l.minimized)
                    .ok_or_else(stale)?;
                let rect = match self {
                    Nudge(side) => layer.drag(
                        match side {
                            Side::Left => [-0.05, 0.],
                            Side::Right => [0.05, 0.],
                            Side::Up => [0., -0.05],
                            Side::Down => [0., 0.05],
                        },
                        false,
                    ),
                    Scale(grow) => layer.drag([if grow { 0.05 } else { -0.05 }; 2], true),
                    _ => {
                        let [_, _, w, h] = layer.rect;
                        [(1. - w).max(0.) / 2., (1. - h).max(0.) / 2., w, h]
                    }
                };
                Edit::Bounds(target, rect)
            }
            Split(vertical) => Edit::Split(target, vertical),
            Zoom => Edit::Zoom(target),
            TakeSize => Edit::TakeSize(target),
            Undo => return Ok(Command::Undo),
            _ => return Err(stale()),
        };
        Ok(edit.command(&board.identity.session))
    }
}

//! Window-local focus history and tab marks. Only confirmed server views
//! enter the history. Switching sessions waits for its validated view before
//! trying to focus an old block ID.
use crate::state::Ui;
use mpx::{
    protocol::Side,
    rex::workspace::{Board, Command, Edit, Identity},
};
use std::collections::BTreeSet;

/// A move at the edge stops there, even though session navigation wraps.
pub(crate) fn adjacent_session(board: &Board, forward: bool) -> Option<&str> {
    let current = board
        .sessions
        .iter()
        .position(|s| s.id == board.identity.session)?;
    let i = if forward {
        current + 1
    } else {
        current.checked_sub(1)?
    };
    board.sessions.get(i).map(|s| s.id.as_str())
}

#[derive(Clone, PartialEq)]
struct Stop {
    session: String,
    pane: String,
}

impl Stop {
    fn current(b: &Board) -> Option<Self> {
        Some(Self {
            session: b.identity.session.clone(),
            pane: b.focused()?.item.id.clone(),
        })
    }

    fn valid(&self, b: &Board) -> bool {
        if self.session != b.identity.session {
            b.sessions.iter().any(|s| s.id == self.session)
        } else {
            b.locations.iter().any(|p| p.item.id == self.pane)
                || b.panes.iter().any(|p| p.item.id == self.pane)
        }
    }
}

#[derive(Default)]
pub(crate) struct Navigation {
    server: Identity,
    trail: Vec<Stop>,
    current: usize,
    pending: Option<usize>,
    jump: Option<Jump>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Jump {
    pub session: String,
    pub tab: String,
    pub pane: Option<String>,
}

impl Jump {
    fn edit(&self, b: &Board) -> Option<Edit<'_>> {
        if self.session != b.identity.session || !b.windows.iter().any(|w| w.id == self.tab) {
            return None;
        }
        if let Some(id) = &self.pane {
            (b.locations
                .iter()
                .any(|p| p.window == self.tab && p.item.id == *id)
                || (b.active == self.tab && b.panes.iter().any(|p| p.item.id == *id)))
            .then_some(Edit::FocusPane(id))
        } else {
            Some(Edit::FocusWindow(&self.tab))
        }
    }
}

impl Navigation {
    pub fn observe(&mut self, b: &Board) -> Option<String> {
        if !b.identity.same_server(&self.server) {
            *self = Self {
                server: b.identity.clone(),
                ..Self::default()
            };
        }
        let active = Stop::current(b)?;
        if let Some(i) = self.pending
            && let Some(target) = self.trail.get(i)
        {
            if target == &active {
                self.current = i;
                self.pending = None;
                return None;
            }
            if self.trail.get(self.current) == Some(&active) {
                return None;
            }
            if target.session == active.session
                && target.valid(b)
                && self.trail[self.current].session != active.session
            {
                // One focus request at most. The next confirmed change
                // wins even if a phone selected a different pane.
                self.current = i;
                return Some(target.pane.clone());
            }
            self.pending = None;
        }
        if self.trail.get(self.current) != Some(&active) {
            self.trail.truncate(self.current + 1);
            self.trail.push(active);
            if self.trail.len() > 128 {
                self.trail.remove(0);
            }
            self.current = self.trail.len() - 1;
        }
        None
    }

    pub fn cancel(&mut self) {
        self.pending = None;
        self.jump = None;
    }

    pub fn arrival(&mut self, old: &Board, next: &Board) -> Option<Jump> {
        if !old.identity.same_server(&next.identity) {
            self.cancel();
            return None;
        }
        if old.identity.session == next.identity.session {
            return None;
        }
        self.jump
            .take()
            .filter(|j| j.session == next.identity.session)
    }

    fn destination(&mut self, b: &Board, forward: bool) -> Option<Command> {
        let mut i = self.pending.unwrap_or(self.current);
        let here = Stop::current(b)?;
        loop {
            i = i.checked_add_signed(if forward { 1 } else { -1 })?;
            let target = self.trail.get(i)?;
            if target == &here || !target.valid(b) {
                continue;
            }
            self.pending = Some(i);
            return Some(if target.session == b.identity.session {
                Edit::FocusPane(&target.pane).command(&target.session)
            } else {
                Command::Select(target.session.clone())
            });
        }
    }

    fn neighbor(&self, b: &Board, side: Side) -> Option<String> {
        let active = b.focused()?;
        if b.zoomed || active.layer.is_some() {
            return None;
        }
        let [x, y, w, h] = active.rect;
        let gap = match side {
            Side::Left => x,
            Side::Up => y,
            Side::Right => 1. - x - w,
            Side::Down => 1. - y - h,
        };
        if gap < 0.0001 {
            return None;
        }
        let coord = |value: f32| (value * 10000.).round() as u16;
        let panes = b
            .panes
            .iter()
            .filter(|p| p.layer.is_none())
            .map(|p| {
                let [x, y, w, h] = p.rect;
                let left = coord(x);
                let top = coord(y);
                let rect = mpx::layout::Rect::new(
                    left,
                    top,
                    coord(x + w).saturating_sub(left + 1),
                    coord(y + h).saturating_sub(top + 1),
                );
                (p.item.id.clone(), rect, p.focused)
            })
            .collect::<Vec<_>>();
        let recent = self
            .trail
            .iter()
            .rev()
            .filter(|s| s.session == b.identity.session)
            .map(|s| s.pane.clone())
            .collect::<Vec<_>>();
        mpx::tui::panes::find_directional(&panes, &active.item.id, side, &recent)
    }
}

#[derive(Default, Clone, PartialEq)]
pub(crate) struct Marks {
    pub unread: BTreeSet<(String, String)>,
    pub muted: BTreeSet<(String, String)>,
    pub collapsed: BTreeSet<String>,
}

impl Marks {
    pub fn observe(&mut self, old: &Board, b: &Board) {
        if !old.identity.same_server(&b.identity) {
            *self = Self::default();
            return;
        }
        if old.identity.session != b.identity.session || old.active != b.active {
            self.unread
                .remove(&(b.identity.session.clone(), b.active.clone()));
            self.collapsed.remove(&b.identity.session);
        }
        if old.sessions != b.sessions {
            self.collapsed
                .retain(|id| b.sessions.iter().any(|s| s.id == *id));
        }
        for set in [&mut self.unread, &mut self.muted] {
            set.retain(|(sid, tab)| {
                if sid == &b.identity.session {
                    b.windows.iter().any(|w| &w.id == tab)
                } else {
                    b.sessions.iter().any(|s| &s.id == sid)
                }
            });
        }
    }
}

impl Ui {
    pub fn jump(self, target: Jump) {
        self.filter(false);
        if target.session == self.session() {
            self.arrive(target);
        } else {
            self.dismiss();
            self.try_send(|s| {
                s.send(Command::Select(target.session.clone()))?;
                self.navigation.with(|h| {
                    h.cancel();
                    h.jump = Some(target);
                });
                Ok(())
            });
        }
    }

    pub fn arrive(self, target: Jump) {
        let edit = self.board.with_untracked(|b| target.edit(b));
        if let Some(edit) = edit {
            self.submit(edit);
        } else {
            self.error
                .set("The selected tab or pane is no longer available.".into());
        }
    }

    pub fn navigate(self, forward: bool) {
        self.navigation.with(|h| h.jump = None);
        let cmd = self
            .board
            .with_untracked(|b| self.navigation.with(|h| h.destination(b, forward)));
        if let Some(cmd) = cmd {
            self.try_send(|s| {
                s.send(cmd)
                    .inspect_err(|_| self.navigation.with(Navigation::cancel))
            });
        }
    }

    pub fn move_pane(self, side: Side) {
        let target = self
            .board
            .with_untracked(|b| self.navigation.with(|h| h.neighbor(b, side)));
        if let (Some(from), Some(to)) = (self.block(), target) {
            self.submit(Edit::Swap(&from, &to));
        }
    }

    pub fn cycle_session(self, forward: bool) {
        let sid = self.board.with_untracked(|b| {
            let current = b.sessions.iter().position(|s| s.id == b.identity.session)?;
            mpx::layout::neighbor(&b.sessions, current, forward).map(|s| s.id.clone())
        });
        if let Some(sid) = sid {
            self.select(sid);
        }
    }

    pub fn collapse(self, id: String, collapse: bool) {
        self.marks.update(|m| {
            if collapse {
                m.collapsed.insert(id);
            } else {
                m.collapsed.remove(&id);
            }
        });
    }

    pub fn transfer_to(self, destination: &str) {
        use mpx::rex::workspace::LayoutAction;
        self.try_send(|s| {
            let cmd = self
                .board
                .with_untracked(|b| LayoutAction::MoveTab.bind(b)?.submit(b, destination))?;
            s.send(cmd)
        });
    }

    pub fn collapse_others(self) {
        self.marks.update(|m| {
            m.collapsed = self.board.with_untracked(|b| {
                b.sessions
                    .iter()
                    .filter(|s| s.id != b.identity.session)
                    .map(|s| s.id.clone())
                    .collect()
            });
        });
    }

    pub fn mark(self, muted: bool) {
        self.mark_tab(self.board.with_untracked(|b| b.active.clone()), muted)
    }

    pub fn mark_tab(self, tab: String, muted: bool) {
        if tab.is_empty() {
            return;
        }
        let key = (self.session(), tab);
        self.marks.update(|m| {
            let set = if muted { &mut m.muted } else { &mut m.unread };
            if !set.remove(&key) {
                set.insert(key);
            }
        });
    }

    pub fn marked(self, tab: &str, muted: bool) -> bool {
        self.board
            .with(|b| self.mark_in(&b.identity.session, tab, muted))
    }

    pub fn mark_in(self, session: &str, tab: &str, muted: bool) -> bool {
        self.marks.with(|m| {
            let set = if muted { &m.muted } else { &m.unread };
            !set.is_empty() && set.contains(&(session.into(), tab.into()))
        })
    }
}

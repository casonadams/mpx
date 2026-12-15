use super::{Action, App, Command, Mode, Prompt};
use crate::command::{Command as Local, PaneCommand, Table};
use crate::keys::{
    self, Event, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as Mods, MouseButton,
    MouseEvent, MouseEventKind as Mouse,
};
use crate::rex::workspace::{Dialog, Edit, Stroke, stroke_name};

impl App {
    pub fn event(&mut self, event: Event) -> Action {
        if !self.online() || !matches!(event, Event::Mouse(_)) {
            self.drag = None;
            self.selecting = None;
        }
        match event {
            Event::Resize(w, h) => {
                self.resize((w, h));
                Action::None
            }
            Event::FocusLost | Event::FocusGained => self.focus_event(event == Event::FocusGained),
            Event::Key(key) => self.key_event(key),
            Event::Paste(text) => self.paste_event(text),
            Event::Mouse(m) if self.online() && matches!(self.mode, Mode::Normal | Mode::Copy) => {
                self.mouse_event(m)
            }
            Event::Mouse(_) => Action::None,
        }
    }

    fn focus_event(&mut self, active: bool) -> Action {
        self.held.clear();
        if self.focus_events {
            self.host_active = active;
            if self.online()
                && let Some(id) = self.focus()
                && let Some(pane) = self.panes.get_mut(&id)
                && let Some(command) =
                    pane.focus_changed(&self.board.identity.session, &id, self.host_active)
            {
                return Action::Send(self.current.clone(), command);
            }
        }
        Action::None
    }

    fn key_event(&mut self, key: KeyEvent) -> Action {
        let sent = self.held.remove(&key.code);
        if key.kind == KeyEventKind::Release {
            // Never run commands on key-up, or leak a shortcut's release
            // into an application that didn't receive its press.
            return if sent && self.online() {
                self.terminal_input(Event::Key(key))
            } else {
                Action::None
            };
        }
        self.notice.clear();
        if self.online()
            && !self.board.shortcuts.is_empty()
            && (self.mode == Mode::Normal || self.mode == Mode::Prefix && self.shortcut.active())
            && let Some(action) = self.bound_key(key)
        {
            return action;
        }
        if self.prefix.matches(&key) && self.mode == Mode::Normal {
            self.mode = Mode::Prefix;
            return Action::None;
        }
        if self.online()
            && matches!(self.mode, Mode::Normal | Mode::Prefix)
            && let Some(binding) = self.tables.lookup(
                if self.mode == Mode::Prefix {
                    Table::Prefix
                } else {
                    Table::Root
                },
                &key,
            )
            && matches!(binding.command, Local::OpenPalette { tab: None })
        {
            return self.palette();
        }
        if self.online()
            && !self.prefix.matches(&key)
            && (self.mode == Mode::Prefix || self.mode == Mode::Normal && self.repeating())
            && let Some(binding) = self.tables.lookup(Table::Prefix, &key)
            && let Local::Pane(PaneCommand::ResizePane { side, cells }) = binding.command
        {
            self.mode = Mode::Normal;
            return self.grow(side, cells);
        }
        match self.mode.clone() {
            Mode::Question => return self.question_key(key),
            Mode::Picker | Mode::Links(_) => return self.pick(key),
            Mode::Palette(rows) => return self.palette_key(key, &rows),
            Mode::Expired => {
                if matches!(key.code, K::Enter | K::Esc) {
                    self.mode = if self.board.identity.session.is_empty() {
                        Mode::Picker
                    } else {
                        Mode::Normal
                    };
                }
                return Action::None;
            }
            Mode::Prompt(prompt) => return self.prompt(prompt, key),
            Mode::Prefix => return self.prefix_command(key),
            Mode::Help => {
                self.mode = Mode::Normal;
                return Action::None;
            }
            Mode::Copy => return self.scroll(key),
            Mode::Normal => (),
        }
        if !self.online() {
            return match key.code {
                K::Char('r') => Action::Reconnect(self.current.clone()),
                K::Char('s') => self.picker(),
                K::Char('q') | K::Esc => Action::Quit,
                _ => Action::None,
            };
        }
        self.terminal_input(Event::Key(key))
    }

    fn paste_event(&mut self, text: String) -> Action {
        if self.mode == Mode::Question {
            if let Some((_, draft)) = &mut self.question {
                let mut value = std::mem::take(&mut draft.text);
                value.extend(text.chars().take(16384));
                draft.edit(value);
            }
            return Action::None;
        }
        if self.mode == Mode::Copy
            && let Some(search) = &mut self.copy.search_prompt
        {
            for ch in text
                .chars()
                .filter(|c| !c.is_control())
                .take(1024usize.saturating_sub(search.prompt.text().len()))
            {
                search.prompt.insert(ch);
            }
            return Action::None;
        }
        let target = if matches!(self.mode, Mode::Palette(_) | Mode::Picker | Mode::Links(_)) {
            self.index = 0;
            self.searching = true;
            Some(&mut self.filter)
        } else if matches!(self.mode, Mode::Prompt(_)) {
            Some(&mut self.text)
        } else {
            None
        };
        if let Some(s) = target {
            s.extend(
                text.chars()
                    .filter(|c| !c.is_control())
                    .take(1024usize.saturating_sub(s.len())),
            );
            if matches!(self.mode, Mode::Palette(_)) {
                self.update_palette();
            }
            return Action::None;
        }
        if self.online() && self.mode == Mode::Normal {
            self.terminal_input(Event::Paste(text))
        } else {
            Action::None
        }
    }

    fn mouse_event(&mut self, m: MouseEvent) -> Action {
        if matches!(
            m.kind,
            Mouse::Drag(MouseButton::Left) | Mouse::Up(MouseButton::Left)
        ) && self.selecting.is_some()
        {
            return self.extend_selection(m);
        }
        self.selecting = None;
        // Include the painted right and bottom borders when locating the
        // frontmost surface. A divider behind a popup cannot own its drag.
        let hit = self.board.panes.iter().rposition(|pane| {
            let r = self.panes[&pane.item.id].rect;
            r.area() > 0
                && (r.x..=r.x + r.width).contains(&m.column)
                && (r.y..=r.y + r.height).contains(&m.row)
        });
        let layer = hit.and_then(|i| self.board.panes[i].layer);
        if let Some(action) = self.divider(m, layer) {
            return action;
        }
        let Some(index) = hit else {
            return Action::None;
        };
        let pane = &self.board.panes[index];
        let focused = pane.focused;
        let id = &pane.item.id;
        let p = &self.panes[id];
        if !p.rect.contains(m.column, m.row) {
            return Action::None;
        }
        if matches!(m.kind, Mouse::Down(_)) && !focused {
            let id = id.clone();
            return self.edit(Edit::FocusPane(&id));
        }
        if self.mode == Mode::Normal
            && !p.stopped
            && !m.modifiers.contains(Mods::SHIFT)
            && let Some((column, row)) = p
                .terminal
                .viewport()
                .point(m.column - p.rect.x, m.row - p.rect.y)
            && let Some(command) = Command::pointer(
                &self.board.identity.session,
                id,
                &p.terminal.screen().modes(),
                MouseEvent { column, row, ..m },
            )
        {
            return Action::Send(self.current.clone(), command);
        }
        if focused {
            self.copy_mouse(m);
        }
        Action::None
    }

    fn terminal_input(&mut self, event: Event) -> Action {
        let Some(id) = self.focus() else {
            return Action::None;
        };
        let surface = &self.panes[&id];
        if self.mode != Mode::Normal || surface.stopped {
            return Action::None;
        }
        let modes = surface.terminal.screen().modes();
        let bytes = match event {
            Event::Key(key) => {
                let reports = self.policy.reports_release(&key, &modes);
                if key.kind == KeyEventKind::Release {
                    if !reports {
                        return Action::None;
                    }
                } else if reports && self.held.len() < 64 {
                    self.held.insert(key.code);
                }
                keys::encode_key(&key, &modes, self.policy)
            }
            Event::Paste(s) => keys::terminal_paste(&s, &modes),
            _ => return Action::None,
        };
        Action::Write(id, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Preview a drag locally. Only send the final ratio, keeping SSH
    /// round trips and child SIGWINCHes independent of the pointer rate.
    fn divider(&mut self, m: MouseEvent, layer: Option<usize>) -> Option<Action> {
        let w = f32::from(self.width);
        let h = f32::from(self.height.saturating_sub(1));
        if matches!(m.kind, Mouse::Down(MouseButton::Left)) {
            self.drag = None;
            for d in self.board.dividers.iter().filter(|d| d.layer == layer) {
                let [x, y, dx, dy] = d.line(d.ratio);
                let at = |v: f32, n: f32| (v * n).round() as u16;
                let hit = if d.horizontal {
                    m.column.saturating_add(1) == at(x, w)
                        && (at(y, h)..at(y + dy, h)).contains(&m.row)
                } else {
                    m.row.saturating_add(1) == at(y, h)
                        && (at(x, w)..at(x + dx, w)).contains(&m.column)
                };
                if hit {
                    self.drag = Some((d.clone(), d.ratio));
                    return Some(Action::None);
                }
            }
        }
        let (d, _) = self.drag.take()?;
        let ratio = d.ratio_at((f32::from(m.column) + 1.) / w, (f32::from(m.row) + 1.) / h);
        if matches!(m.kind, Mouse::Up(MouseButton::Left)) {
            return Some(self.edit(Edit::Resize(&d, ratio)));
        }
        self.drag = Some((d, ratio));
        Some(Action::None)
    }

    pub(super) fn focus(&self) -> Option<String> {
        self.board.focused().map(|v| v.item.id.clone())
    }

    pub(super) fn edit(&self, edit: Edit<'_>) -> Action {
        Action::Send(
            self.current.clone(),
            edit.command(&self.board.identity.session),
        )
    }

    pub(super) fn repeating(&self) -> bool {
        self.last_resize
            .as_ref()
            .is_some_and(|(_, _, until)| std::time::Instant::now() < *until)
    }

    pub(super) fn grow(&mut self, side: crate::layout::tree::Side, cells: u16) -> Action {
        let Some(d) = self.board.border(side) else {
            self.notice = "No divider on that side".into();
            return Action::None;
        };
        let total = if d.horizontal {
            self.width
        } else {
            self.height.saturating_sub(1)
        };
        let from = self
            .last_resize
            .as_ref()
            .filter(|(id, _, _)| *id == d.id && self.repeating())
            .map_or(d.ratio, |(_, ratio, _)| *ratio);
        let ratio = d.grow(from, f32::from(cells) / f32::from(total.max(1)));
        let until = std::time::Instant::now() + crate::tui::keymap::REPEAT_WINDOW;
        self.last_resize = Some((d.id.clone(), ratio, until));
        self.edit(Edit::Resize(d, ratio))
    }

    pub(super) fn swap_pane(&mut self, next: bool) -> Action {
        if let Some(edit) = self.board.swap_pane(next) {
            return self.edit(edit);
        }
        self.notice = "Select a tiled pane with a visible neighbor".into();
        Action::None
    }

    fn bound_key(&mut self, key: KeyEvent) -> Option<Action> {
        let prefix = self.mode == Mode::Normal && self.prefix.matches(&key);
        let result = self.shortcut.press(
            &self.board,
            &stroke_name(key),
            key.kind == KeyEventKind::Repeat,
            std::time::Instant::now(),
        );
        match result {
            Ok(Stroke::Pass) => None,
            Ok(Stroke::Consumed) => {
                // Keep tmux bindings available when the next key does not
                // complete a configured sequence starting with the prefix.
                self.mode = if prefix && self.shortcut.active() {
                    Mode::Prefix
                } else {
                    Mode::Normal
                };
                Some(Action::None)
            }
            Ok(Stroke::Send(command)) => {
                self.mode = Mode::Normal;
                Some(Action::Send(self.current.clone(), command))
            }
            Err(e) => {
                self.notice = e.to_string();
                self.mode = Mode::Normal;
                Some(Action::None)
            }
        }
    }

    pub(super) fn prefix_command(&mut self, key: KeyEvent) -> Action {
        self.mode = Mode::Normal;
        if self.prefix.matches(&key) {
            return self.focus().map_or(Action::None, |id| {
                let data = keys::encode_key(
                    &key,
                    &self.panes[&id].terminal.screen().modes(),
                    self.policy,
                );
                Action::Write(id, String::from_utf8_lossy(&data).into_owned())
            });
        }
        let id = self.focus().unwrap_or_default();
        match key.code {
            K::Char('d') => Action::Quit,
            K::Char('s' | 'w') => self.picker(),
            K::Char('r') => Action::Reconnect(self.current.clone()),
            K::Char('?') => {
                self.mode = Mode::Help;
                Action::None
            }
            K::Char(':') => self.ask(Prompt::Command, String::new()),
            _ if !self.online() => Action::None,
            K::Char('C') => self.dialog(Dialog::NewSession),
            K::Char('$') => self.dialog(Dialog::RenameSession),
            K::Char(',') => self.dialog(Dialog::RenameWindow),
            K::Char('u') => Action::Send(self.current.clone(), Command::Undo),
            K::Char('c') => self.edit(Edit::NewWindow("Shell")),
            K::Char('n') => self.edit(Edit::NextWindow),
            K::Char('p') => self.edit(Edit::PreviousWindow),
            K::Char(n @ '1'..='9') => self
                .board
                .windows
                .get(n as usize - '1' as usize)
                .map_or(Action::None, |w| self.edit(Edit::FocusWindow(&w.id))),
            K::Char('l') if self.board.windows.iter().any(|w| w.id == self.previous) => {
                self.edit(Edit::FocusWindow(&self.previous))
            }
            _ if id.is_empty() => Action::None,
            K::Char(']') => {
                if self.last_copy.is_empty() {
                    self.notice = "No selection copied in this session".into();
                    Action::None
                } else {
                    self.event(Event::Paste(self.last_copy.clone()))
                }
            }
            K::Char('[') | K::PageUp => {
                self.enter_copy();
                if key.code == K::PageUp && self.mode == Mode::Copy {
                    return self.scroll(key);
                }
                Action::None
            }
            K::Char('x') => self.dialog(Dialog::ClosePane),
            K::Char('&') => self.dialog(Dialog::CloseWindow),
            K::Char('z') => self.edit(Edit::Zoom(&id)),
            K::Char('%' | '"') => self.edit(Edit::Split(&id, key.code == K::Char('"'))),
            K::Char('{') => self.swap_pane(false),
            K::Char('}') => self.swap_pane(true),
            K::Char('o') => self.edit(Edit::NextPane),
            K::Char('O') => self.edit(Edit::PreviousPane),
            K::Char('t') => self.edit(Edit::TakeSize(&id)),
            _ => {
                let direction = match key.code {
                    K::Left | K::Char('h') => "left",
                    K::Right | K::Char('l') => "right",
                    K::Up | K::Char('k') => "up",
                    K::Down | K::Char('j') => "down",
                    _ => return Action::None,
                };
                self.edit(Edit::Direction(direction))
            }
        }
    }
}

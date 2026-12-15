//! Local editing in the chooser, command prompt and workspace forms.
use super::{Action, App, Command, Mode, Phase, Profile, Prompt};
use crate::command::{self, Command as Local, PaneCommand};
use crate::keys::{KeyCode as K, KeyEvent, KeyModifiers as Mods};
use crate::rex::workspace::{Dialog, Edit};

impl App {
    pub(super) fn picker(&mut self) -> Action {
        self.mode = Mode::Picker;
        self.searching = false;
        self.filter.clear();
        self.index = self
            .choices()
            .iter()
            .position(|r| {
                r.peer == self.current && r.session.as_deref() == Some(&self.board.identity.session)
            })
            .unwrap_or(0);
        Action::Discover
    }

    pub(super) fn ask(&mut self, prompt: Prompt, text: String) -> Action {
        self.mode = Mode::Prompt(prompt);
        self.text = text;
        Action::None
    }

    pub(super) fn links(&mut self) -> Action {
        if let Some(pane) = self
            .board
            .focused()
            .and_then(|p| self.panes.get(&p.item.id))
        {
            let urls = pane.terminal.link_history();
            if urls.is_empty() {
                self.notice = "No links in this pane".into();
            } else {
                self.mode = Mode::Links(urls.into());
                self.index = 0;
                self.filter.clear();
                self.searching = false;
            }
        }
        Action::None
    }

    pub(super) fn pick(&mut self, key: KeyEvent) -> Action {
        if self.searching {
            match key.code {
                K::Esc => {
                    self.searching = false;
                    self.filter.clear();
                    self.index = 0;
                    return Action::None;
                }
                K::Char(c) if !c.is_control() && self.filter.len() < 512 => {
                    self.filter.push(c);
                    self.index = 0;
                    return Action::None;
                }
                K::Backspace => {
                    self.filter.pop();
                    self.index = 0;
                    return Action::None;
                }
                _ => (),
            }
        }
        if let Mode::Links(history) = &self.mode {
            let items = crate::tui::copy::matching_lines(history, &self.filter);
            if matches!(key.code, K::Enter | K::Char('y'))
                && let Some(url) = items.get(self.index)
            {
                let text = url.text.to_owned();
                self.mode = Mode::Normal;
                self.notice = "Link copied".into();
                return self.yank(text);
            }
            return self.navigate(key, items.len());
        }
        let choices = self.choices();
        let Some(row) = choices
            .get(self.index.min(choices.len().saturating_sub(1)))
            .cloned()
        else {
            self.filter.clear();
            self.searching = false;
            return Action::None;
        };
        let peer = self.peer(&row.peer).expect("listed peer");
        match key.code {
            K::Char('a') => self.ask(Prompt::Address(None), String::new()),
            K::Char('e' | 'x') if !peer.saved => {
                self.notice = "Only saved device hosts can be edited or forgotten here".into();
                Action::None
            }
            K::Char('e') => {
                let value = format!("{} = {}", row.peer, peer.endpoints.join(", "));
                self.ask(Prompt::Address(Some(row.peer)), value)
            }
            K::Char('x') => self.ask(Prompt::Forget(row.peer), String::new()),
            K::Char('n') => {
                if !matches!(peer.phase, Phase::Online | Phase::Available) {
                    self.notice = "Connect to this host first".into();
                    return Action::None;
                }
                self.ask(Prompt::Create(row.peer), String::new())
            }
            K::Enter => {
                self.searching = false;
                Action::Select(row)
            }
            K::Char('r') => Action::Discover,
            _ => self.navigate(key, choices.len()),
        }
    }

    pub(super) fn navigate(&mut self, key: KeyEvent, count: usize) -> Action {
        let last = count.saturating_sub(1);
        let delta = match key.code {
            K::Char('/') => {
                self.searching = true;
                return Action::None;
            }
            K::Esc | K::Char('q') => {
                if self.board.identity.session.is_empty() {
                    return Action::Quit;
                }
                self.mode = Mode::Normal;
                return Action::None;
            }
            K::Char('g') | K::Home => {
                self.index = 0;
                return Action::None;
            }
            K::Char('G') | K::End => {
                self.index = last;
                return Action::None;
            }
            K::Char('j') | K::Down => 1,
            K::Char('k') | K::Up => -1,
            K::PageUp => -(self.height.saturating_sub(2) as isize),
            K::PageDown => self.height.saturating_sub(2) as isize,
            K::Char('d') if key.modifiers.contains(Mods::CONTROL) => self.height as isize / 2,
            K::Char('u') if key.modifiers.contains(Mods::CONTROL) => -(self.height as isize) / 2,
            _ => return Action::None,
        };
        self.index = self.index.saturating_add_signed(delta).min(last);
        Action::None
    }

    pub(super) fn prompt(&mut self, p: Prompt, key: KeyEvent) -> Action {
        let from_picker = matches!(
            p,
            Prompt::Address(_) | Prompt::Forget(_) | Prompt::Create(_)
        );
        let return_to = if from_picker {
            Mode::Picker
        } else {
            Mode::Normal
        };
        if key.code == K::Esc {
            self.mode = return_to;
            return Action::None;
        }
        if let Prompt::Forget(host) = p {
            self.mode = Mode::Picker;
            return if key.code == K::Char('y') {
                Action::Forget(host)
            } else {
                Action::None
            };
        }
        if let Prompt::Workspace(form) = &p
            && form.dialog.confirm()
        {
            self.mode = Mode::Normal;
            return if key.code == K::Char('y') {
                self.submit_form(form)
            } else {
                Action::None
            };
        }
        match key.code {
            K::Enter => (),
            K::Char('u') if key.modifiers.contains(Mods::CONTROL) => {
                self.text.clear();
                return Action::None;
            }
            K::Char(c) if !c.is_control() && self.text.len() < 1024 => {
                self.text.push(c);
                return Action::None;
            }
            K::Backspace => {
                self.text.pop();
                return Action::None;
            }
            _ => return Action::None,
        }
        let typed = self.text.trim().to_string();
        self.mode = return_to;
        match p {
            Prompt::Address(old) => {
                let (label, addr) = typed.split_once('=').unwrap_or(("", &typed));
                match Profile::from_fields(label, addr) {
                    Ok(p) => Action::Save(old, p),
                    Err(e) => {
                        self.mode = Mode::Prompt(Prompt::Address(old));
                        self.notice = e.to_string();
                        Action::None
                    }
                }
            }
            Prompt::Create(host) => Action::Send(host, Command::New(typed)),
            Prompt::Workspace(form) => {
                let action = self.submit_form(&form);
                if matches!(action, Action::None) && self.online() {
                    self.mode = Mode::Prompt(Prompt::Workspace(form));
                }
                action
            }
            Prompt::Command => self.command_line(&typed),
            Prompt::Forget(_) => Action::None,
        }
    }

    fn submit_form(&mut self, form: &crate::rex::workspace::Form) -> Action {
        if !self.online() {
            self.notice = "Reconnect first".into();
            return Action::None;
        }
        match form.submit(&self.board, &self.text) {
            Ok(cmd) => Action::Send(self.current.clone(), cmd),
            Err(err) => {
                self.notice = err.to_string();
                Action::None
            }
        }
    }

    fn command_line(&mut self, line: &str) -> Action {
        match line {
            "q" | "quit" | "detach" => Action::Quit,
            "split" | "sp" => self.prefix_command(KeyEvent::new(K::Char('"'), Mods::NONE)),
            "vsplit" | "vs" => self.prefix_command(KeyEvent::new(K::Char('%'), Mods::NONE)),
            "hosts" | "sessions" | "choose-tree" => self.picker(),
            "links" => self.links(),
            "palette" if self.online() => self.palette(),
            "new-window" | "tabnew" => self.edit(Edit::NewWindow("Shell")),
            "undo" | "undo-close" => Action::Send(self.current.clone(), Command::Undo),
            cmd if cmd == "resize-pane" || cmd.starts_with("resize-pane ") => {
                match command::parse(cmd) {
                    Ok(Local::Pane(PaneCommand::ResizePane { side, cells })) => {
                        self.grow(side, cells)
                    }
                    Ok(Local::Zoom) => self
                        .focus()
                        .map_or(Action::None, |id| self.edit(Edit::Zoom(&id))),
                    _ => {
                        self.notice = "Usage: resize-pane -L|-R|-U|-D [cells] or -Z".into();
                        Action::None
                    }
                }
            }
            "swap-pane" | "swap-pane -D" => self.swap_pane(true),
            "swap-pane -U" => self.swap_pane(false),
            cmd if cmd == "move-window" || cmd.starts_with("move-window ") => {
                let n = cmd
                    .strip_prefix("move-window -t ")
                    .and_then(|s| s.trim().parse().ok());
                if let Some(slot) = n.filter(|i| (1..=self.board.windows.len()).contains(i)) {
                    self.board
                        .move_window(slot)
                        .map_or(Action::None, |edit| self.edit(edit))
                } else {
                    self.notice =
                        format!("Usage: move-window -t N (1–{})", self.board.windows.len());
                    Action::None
                }
            }
            "popup" | "display-popup" => self.edit(Edit::NewLayer),
            "float" => self
                .board
                .focused()
                .map_or(Action::None, |pane| self.edit(Edit::Float(&pane.item.id))),
            "minimize" => self
                .board
                .layers
                .iter()
                .find(|l| l.focused)
                .map_or(Action::None, |layer| self.edit(Edit::Minimize(&layer.id))),
            "restore" => self
                .board
                .layers
                .iter()
                .rev()
                .find(|l| l.minimized)
                .map_or(Action::None, |layer| self.edit(Edit::Restore(&layer.id))),
            "new" | "new-session" => self.dialog(Dialog::NewSession),
            cmd if cmd.starts_with("do ") => match self.board.configured_action(cmd[3..].trim()) {
                Ok(command) => Action::Send(self.current.clone(), command),
                Err(e) => {
                    self.notice = e.to_string();
                    Action::None
                }
            },
            "help" => {
                self.mode = Mode::Help;
                Action::None
            }
            _ => {
                self.notice = "Unknown command, try :help".into();
                Action::None
            }
        }
    }
}

use std::{
    io::{self, Write},
    path::PathBuf,
};

use super::{
    OverlayAction,
    nav::{ListState, has_ctrl},
    widgets::{self, Span},
};
use crate::{
    keys::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    rex::hosts::{Profile, Profiles},
    tui::{
        prompt::PromptState,
        remote::{self, RemoteChoice, RemoteConnection},
    },
};
use tokio::task::JoinHandle;

pub struct Hosts {
    path: PathBuf,
    profiles: Profiles,
    list: ListState,
    host: Option<(String, Vec<RemoteChoice>)>,
    form: Option<PromptState>,
    pending: Option<JoinHandle<Result<Update, String>>>,
    notice: String,
    local: bool,
}

pub(in crate::tui) enum Update {
    Sessions(String, Vec<RemoteChoice>),
    Attach(String, RemoteConnection),
}

impl Drop for Hosts {
    fn drop(&mut self) {
        if let Some(task) = self.pending.take() {
            task.abort();
        }
    }
}

impl Hosts {
    pub(in crate::tui) fn new(path: PathBuf, local: bool) -> Self {
        let (profiles, notice) = match Profiles::read(&path) {
            Ok(profiles) => (profiles, String::new()),
            Err(e) => (Profiles::default(), e.to_string()),
        };
        Self {
            path,
            profiles,
            list: ListState::default(),
            host: None,
            form: None,
            pending: None,
            notice,
            local,
        }
    }

    pub(in crate::tui) async fn receive(&mut self) -> Option<(String, RemoteConnection)> {
        if !self.pending.as_ref().is_some_and(JoinHandle::is_finished) {
            return None;
        }
        match self.pending.take()?.await {
            Ok(Ok(Update::Sessions(host, sessions))) => {
                self.notice = if sessions.is_empty() {
                    "No native mpx sessions. Start a session on that host.".into()
                } else {
                    String::new()
                };
                self.host = Some((host, sessions));
                self.list = ListState::default();
            }
            Ok(Ok(Update::Attach(host, connection))) => return Some((host, connection)),
            Ok(Err(error)) => self.notice = error,
            Err(error) => self.notice = error.to_string(),
        }
        None
    }

    pub(in crate::tui) fn error(&mut self, error: String) {
        self.notice = error;
    }

    fn rows(&self) -> usize {
        self.host.as_ref().map_or(
            self.profiles.hosts.len() + usize::from(self.local),
            |(_, rows)| rows.len(),
        )
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> OverlayAction {
        if let Some(mut form) = self.form.take() {
            match key.code {
                KeyCode::Enter => {
                    if let Err(error) = self.save(&form.text()) {
                        self.notice = error;
                        self.form = Some(form);
                    }
                    return OverlayAction::None;
                }
                KeyCode::Esc => return OverlayAction::None,
                KeyCode::Backspace => form.backspace(),
                KeyCode::Delete => form.delete(),
                KeyCode::Left => form.left(),
                KeyCode::Right => form.right(),
                KeyCode::Home => form.home(),
                KeyCode::End => form.end(),
                KeyCode::Char(c)
                    if !has_ctrl(key)
                        && !key.modifiers.contains(KeyModifiers::ALT)
                        && form.char_count() < 1024 =>
                {
                    form.insert(c)
                }
                _ => {}
            }
            self.form = Some(form);
            return OverlayAction::None;
        }
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            if let Some(task) = self.pending.take() {
                task.abort();
                self.notice.clear();
            } else if self.host.take().is_some() {
                self.list = ListState::default();
                self.notice.clear();
            } else {
                return OverlayAction::Close;
            }
        } else if self.pending.is_none() && !self.list.motion(key, self.rows()) && !has_ctrl(key) {
            match key.code {
                KeyCode::Char('a') if self.host.is_none() => {
                    self.form = Some(PromptState::default());
                    self.notice.clear();
                }
                KeyCode::Enter => return self.select(),
                _ => {}
            }
        }
        OverlayAction::None
    }

    pub(in crate::tui) fn paste(&mut self, text: &str) {
        if let Some(form) = &mut self.form {
            let room = 1024usize.saturating_sub(form.char_count());
            for ch in text.chars().take(room).filter(|ch| !ch.is_control()) {
                form.insert(ch);
            }
        }
    }

    fn save(&mut self, text: &str) -> Result<(), String> {
        let (label, address) = text
            .split_once('=')
            .ok_or("Enter a label = full SSH address")?;
        let address = remote::endpoint(address.trim())?.uri();
        let profile = Profile::from_fields(label, &address).map_err(|e| e.to_string())?;
        self.profiles = Profiles::change(&self.path, |profiles| profiles.save(None, profile))
            .map_err(|e| e.to_string())?;
        self.list.cursor = self
            .profiles
            .hosts
            .iter()
            .position(|profile| profile.label == label.trim())
            .unwrap_or(0)
            + usize::from(self.local);
        self.notice = "Host saved. Enter to list its sessions.".into();
        Ok(())
    }

    fn select(&mut self) -> OverlayAction {
        if let Some((label, rows)) = &self.host {
            if self.list.cursor < rows.len() {
                let label = label.clone();
                let choice = rows[self.list.cursor].clone();
                self.pending = Some(tokio::spawn(async move {
                    Ok(Update::Attach(label, choice.open().await?))
                }));
                self.notice = "Opening session…".into();
            }
        } else if self.local && self.list.cursor == 0 {
            return OverlayAction::LocalSession;
        } else if let Some(profile) = self
            .profiles
            .hosts
            .get(self.list.cursor - usize::from(self.local))
            .cloned()
        {
            let label = profile.label.clone();
            self.pending = Some(tokio::spawn(async move {
                Ok(Update::Sessions(label, remote::list(profile).await?))
            }));
            self.notice = "Connecting…".into();
        }
        OverlayAction::None
    }

    pub fn render<W: Write>(&self, out: &mut W, area: Rect) -> io::Result<()> {
        let title = self
            .host
            .as_ref()
            .map_or("Remote hosts", |(host, _)| host.as_str());
        let footer = if self.form.is_some() {
            "Enter save  Esc cancel"
        } else if self.host.is_some() {
            "Enter attach  Esc hosts"
        } else {
            "a add host  Enter select  Esc close"
        };
        widgets::draw_panel(out, area, title, footer)?;
        let prompt = self
            .form
            .as_ref()
            .map(|form| format!("label = ssh://user@host/path: {}_", form.text()))
            .or_else(|| (!self.notice.is_empty()).then(|| self.notice.clone()));
        let rows = widgets::body(area, prompt.is_some());
        if let Some(text) = prompt {
            widgets::draw_prompt(out, area, &widgets::printable(&text))?;
        }
        if self.rows() == 0 && self.form.is_none() && self.notice.is_empty() {
            return widgets::put_row(
                out,
                rows,
                0,
                &[Span::dim("No hosts. Press a to add one.")],
                false,
            );
        }
        for (y, idx) in self
            .list
            .window(self.list.cursor, self.rows(), rows.height as usize)
            .enumerate()
        {
            let mut spans = Vec::new();
            if let Some((_, sessions)) = &self.host {
                spans.push(Span::plain(widgets::printable(&sessions[idx].name)));
            } else if idx == 0 && self.local {
                spans.push(Span::plain("Local"));
            } else {
                let profile = &self.profiles.hosts[idx - usize::from(self.local)];
                spans.push(Span::plain(profile.label.as_str()));
                spans.push(Span::dim(format!("  {}", profile.endpoints[0])));
            }
            widgets::put_row(out, rows, y as u16, &spans, idx == self.list.cursor)?;
        }
        Ok(())
    }
}

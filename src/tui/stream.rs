//! Gap-free pane output: each screen tracks the byte offset it has absorbed, and every event is
//! checked against that offset. Missing bytes are fetched from the daemon's log.

use std::time::Instant;

use tracing::Level;

use super::app::App;
use super::panes::{has_scrollback, load_pane};
use crate::protocol::StreamEvent;
use crate::vt::{Alert, VtScreen};

/// Largest gap a pane coming into view catches up on by reading it: three quarters of the log a
/// pane keeps, so the bytes are still there. Reading them replays the program's output exactly;
/// a rebuild from the log cannot once the log has dropped what the program painted only once.
pub(super) const CATCH_UP_MAX: u64 = (crate::buffer::RING_CAPACITY as u64) * 3 / 4;

/// Size of a screen whose pane has not been sized yet.
pub(super) const DEFAULT_SIZE: (u16, u16) = (80, 24);

/// What to do with one output chunk, given the offset the pane's screen expects next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputPlan {
    /// Continues the stream exactly: feed the chunk.
    Feed,
    /// Already covered by the screen (or the pane has no baseline yet, and its load will cover it).
    Skip,
    /// Bytes are missing before the chunk, or it overlaps the expected offset: fetch from the log.
    Fetch,
}

/// Decides how a chunk spanning `offset..next` applies to a screen expecting `expected`.
pub fn plan_output(expected: Option<u64>, offset: u64, next: u64) -> OutputPlan {
    match expected {
        None => OutputPlan::Skip,
        Some(expected) if next <= expected => OutputPlan::Skip,
        Some(expected) if offset == expected => OutputPlan::Feed,
        Some(_) => OutputPlan::Fetch,
    }
}

/// Drops each `Lagged` that a later one of the same subscription supersedes: catching up once,
/// after the last, covers everything the earlier ones would have.
pub fn drop_superseded_lagged(batch: &mut Vec<(u64, StreamEvent)>) {
    let mut later = Vec::new();
    let keep: Vec<bool> = batch
        .iter()
        .rev()
        .map(|(generation, event)| {
            if !matches!(event, StreamEvent::Lagged) {
                return true;
            }
            let first_from_end = !later.contains(generation);
            later.push(*generation);
            first_from_end
        })
        .collect();
    let mut keep = keep.into_iter().rev();
    batch.retain(|_| keep.next().unwrap_or(true));
}

impl App {
    /// Applies one event from the current subscription. Returns true when the layout must be refetched.
    pub async fn apply_event(&mut self, event: StreamEvent) -> bool {
        match event {
            StreamEvent::Output {
                name,
                data,
                offset,
                next,
            } => {
                self.apply_output(&name, &data, offset, next).await;
                false
            }
            StreamEvent::Exit { name, .. } => {
                self.vt.remove(&name);
                self.expected.remove(&name);
                self.pane_dims.remove(&name);
                self.forget_history(&name);
                true
            }
            // Panes created or rearranged from outside (an agent's split, `mpx focus`) show at
            // once, not at the next tick.
            StreamEvent::Spawned { .. } | StreamEvent::Layout => true,
            StreamEvent::Respawned { name } => {
                self.forget_screen(&name);
                self.forget_history(&name);
                true
            }
            StreamEvent::Bindings => {
                self.apply_bindings().await;
                true
            }
            StreamEvent::Lagged => {
                self.catch_up_after_lag().await;
                true
            }
            StreamEvent::Refresh => {
                self.canvas.invalidate();
                true
            }
            // `on_stream` ends the TUI or runs the command before events reach here.
            StreamEvent::Detached
            | StreamEvent::Run { .. }
            | StreamEvent::Resized { .. }
            | StreamEvent::Themed { .. }
            | StreamEvent::Reported { .. } => false,
        }
    }

    /// Output for a pane in copy mode is not applied: the view stays as it was entered, like
    /// tmux's, and leaving copy mode brings the screen up to date from the pane's log. Output
    /// for a pane that is not shown is not applied either: its screen keeps its offset and
    /// catches up when the pane comes into view.
    async fn apply_output(&mut self, name: &str, data: &str, offset: u64, next: u64) {
        if !self.keeps_screen(name) || self.in_copy_mode(name) {
            return;
        }
        match plan_output(self.expected.get(name).copied(), offset, next) {
            OutputPlan::Skip => {}
            OutputPlan::Feed => self.feed(name, data, next),
            OutputPlan::Fetch => {
                self.catch_up(name).await;
                self.apply_after_fetch(name, data, offset, next).await;
            }
        }
    }

    /// Applies a chunk once the log has been read up to the expected offset; a chunk still out of
    /// step after that means the screen cannot be patched, so the pane is rebuilt.
    async fn apply_after_fetch(&mut self, name: &str, data: &str, offset: u64, next: u64) {
        match plan_output(self.expected.get(name).copied(), offset, next) {
            OutputPlan::Feed => self.feed(name, data, next),
            OutputPlan::Skip => {}
            OutputPlan::Fetch => self.resync_pane(name).await,
        }
    }

    /// Whether the TUI keeps `name`'s screen up to date: it is on screen, or holds a parked copy
    /// view. Other panes are rebuilt from their log when they come into view, so output nobody
    /// sees costs no parsing.
    pub fn keeps_screen(&self, name: &str) -> bool {
        self.panes.iter().any(|(pane, ..)| pane == name) || self.parked_copy.contains_key(name)
    }

    /// Panes that just came into view may have missed output while hidden (the daemon sends only
    /// the active window's): each is brought up to date.
    pub async fn refresh_newly_shown(&mut self, before: &[String]) {
        let fresh: Vec<String> = self
            .panes
            .iter()
            .map(|(name, ..)| name.clone())
            .filter(|name| !before.contains(name))
            .collect();
        for name in fresh {
            self.bring_up_to_date(&name).await;
        }
    }

    /// Nothing missed keeps the screen as it is; a gap the log still holds is fetched and fed; a
    /// larger one, or a log that restarted below the screen's offset (the pane respawned), rebuilds
    /// the pane from its log (with scrollback for a parked copy view).
    async fn bring_up_to_date(&mut self, name: &str) {
        if let Some(expected) = self.expected.get(name).copied() {
            let Ok((_, end)) = self.client.logs(name, None, false, Some(u64::MAX)).await else {
                return;
            };
            if end == expected {
                return;
            }
            if end > expected && end - expected <= CATCH_UP_MAX {
                self.catch_up(name).await;
                return;
            }
        }
        if self.parked_copy.contains_key(name) {
            self.resync_pane(name).await;
        } else {
            self.forget_screen(name);
        }
    }

    /// Drops a hidden pane's screen; the next frame that shows it reloads it at its size.
    fn forget_screen(&mut self, name: &str) {
        self.vt.remove(name);
        self.expected.remove(name);
        self.pane_dims.remove(name);
    }

    fn feed(&mut self, name: &str, data: &str, next: u64) {
        let vt = self
            .vt
            .entry(name.to_string())
            .or_insert_with(|| VtScreen::live(DEFAULT_SIZE.0 as usize, DEFAULT_SIZE.1 as usize));
        vt.feed(data.as_bytes());
        if vt.take_alerts().contains(&Alert::Bell) {
            self.outer.bells.push(name.to_string());
        }
        let pass = vt.take_passthroughs();
        if self.remote_host().is_none()
            && self
                .config
                .allow_passthrough
                .allows(name == self.active_pane)
        {
            for sequence in &pass {
                self.host.colors.follow(&self.host.original, sequence);
            }
            self.passthroughs.extend(pass);
        }
        self.expected.insert(name.to_string(), next);
    }

    /// Feeds the bytes a pane is missing, read from the log since its expected offset.
    pub(super) async fn catch_up(&mut self, name: &str) {
        let Some(since) = self.expected.get(name).copied() else {
            return;
        };
        let started = Instant::now();
        if let Ok((data, next)) = self.client.logs(name, None, false, Some(since)).await {
            if let Some(vt) = self.vt.get_mut(name) {
                vt.feed(data.as_bytes());
                let _ = vt.take_passthroughs();
            }
            self.expected.insert(name.to_string(), next);
            let what = format!("tui catching up pane {name} on {} bytes", data.len());
            self.log_if_slow(&what, started.elapsed());
        }
    }

    /// Rebuilds one pane's screen from its full log at its current size, keeping scrollback if it
    /// had some.
    async fn resync_pane(&mut self, name: &str) {
        let history = self.vt.get(name).map_or(0, |vt| vt.grid().history_limit);
        let started = Instant::now();
        self.reload_pane(name, history).await;
        let message = format!(
            "rebuilt pane {name} from its full log ({history} lines of scrollback) in {}ms",
            started.elapsed().as_millis()
        );
        self.log_event(Level::INFO, &message);
    }

    async fn reload_pane(&mut self, name: &str, history: usize) {
        let size = self
            .client
            .status(name)
            .await
            .ok()
            .and_then(|info| info.size)
            .or_else(|| {
                self.vt
                    .get(name)
                    .map(|vt| (vt.grid().cols as u16, vt.grid().rows as u16))
            })
            .or_else(|| self.pane_dims.get(name).copied())
            .unwrap_or(DEFAULT_SIZE);
        if let Some((mut screen, next)) = load_pane(&mut self.client, name, size, history).await {
            let _ = screen.take_passthroughs();
            self.vt.insert(name.to_string(), screen);
            self.expected.insert(name.to_string(), next);
        }
    }

    /// Gives `name` its scrollback for copy mode, rebuilt from the pane's log: live panes keep
    /// none in the TUI.
    pub async fn load_scrollback(&mut self, name: &str) {
        if self.vt.get(name).is_some_and(has_scrollback) || self.adopt_warm(name).await {
            return;
        }
        let started = Instant::now();
        self.reload_pane(name, self.config.session.scrollback_lines)
            .await;
        let what = format!("tui building pane {name}'s scrollback");
        self.log_if_slow(&what, started.elapsed());
    }

    /// Ends `name`'s frozen copy-mode view: its scrollback is dropped now and the output that
    /// arrived meanwhile is fed from the log before the next frame, instead of replaying the
    /// whole log.
    pub fn release_scrollback(&mut self, name: &str) {
        if let Some(vt) = self.vt.get_mut(name) {
            vt.grid_mut().set_history_limit(0);
            self.released.push(name.to_string());
        }
        self.warm_scrollback();
    }

    /// Brings the screens just released from copy mode up to date.
    pub async fn catch_up_released(&mut self) {
        for name in std::mem::take(&mut self.released) {
            self.bring_up_to_date(&name).await;
        }
    }

    /// After the subscriber lagged, events were dropped: each shown live pane catches up on the
    /// output it missed, and the key bindings, whose change may be among them, are reloaded.
    /// Copy-mode views stay as entered and catch up when left; hidden panes keep their offset and
    /// catch up when they come into view.
    async fn catch_up_after_lag(&mut self) {
        let started = Instant::now();
        let live: Vec<String> = self
            .shown_screens()
            .into_iter()
            .filter(|name| !self.in_copy_mode(name))
            .collect();
        let panes = live.len();
        for name in live {
            self.bring_up_to_date(&name).await;
        }
        self.apply_bindings().await;
        let message = format!(
            "missed output (lagged): caught up {panes} panes in {}ms",
            started.elapsed().as_millis()
        );
        self.log_event(Level::INFO, &message);
    }

    /// Panes with a screen the TUI keeps up to date.
    fn shown_screens(&self) -> Vec<String> {
        let screens = self.expected.keys();
        screens
            .filter(|name| self.keeps_screen(name))
            .cloned()
            .collect()
    }
}

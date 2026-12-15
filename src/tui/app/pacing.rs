use std::time::{Duration, Instant};

use super::state::{App, FramePacing, Mode};

/// A short burst (e.g. a pager page split across reads) can draw at once.
pub const FRAMES_PER_BUDGET: usize = 4;
/// Restore one frame at a time so a sustained stream doesn't alternate
/// between drawing four times back-to-back and waiting 16 ms.
const FRAME_INTERVAL: Duration = Duration::from_millis(4);
pub const FRAME_BUDGET: Duration = FRAME_INTERVAL.saturating_mul(FRAMES_PER_BUDGET as u32);
/// Output of the focused pane this soon after a keypress is likely its response (the terminal's
/// echo, then the program's answer): its frames are drawn at once, past the budget.
pub const TYPING_WINDOW: Duration = Duration::from_millis(100);
/// Frames per keypress drawn past the budget, so a flood started by a keypress (Enter on
/// `cat bigfile`) still cannot starve input.
pub const TYPING_FRAMES: u8 = 16;

/// Reuse a pending frame. Otherwise draw now if at least one frame is
/// available, or when the first one becomes available.
pub fn next_frame(
    replenished_at: Option<Instant>,
    now: Instant,
    pending: Option<Instant>,
) -> Instant {
    if let Some(due) = pending {
        return due;
    }
    let spent = replenished_at.unwrap_or(now).saturating_duration_since(now);
    now + spent.saturating_sub(FRAME_BUDGET - FRAME_INTERVAL)
}

/// Whether to draw after a wake-up. Pane output waits for its frame unless that frame is already
/// due (drawn now rather than through a timer, which would add up to a millisecond); a key that
/// only went to a pane changes nothing until the pane answers; anything else shows at once.
pub fn needs_redraw(
    output: bool,
    forwarded: bool,
    frame_due: Option<Instant>,
    now: Instant,
) -> bool {
    let due = frame_due.is_some_and(|at| at <= now);
    due || !(output || forwarded)
}

impl FramePacing {
    /// Bound the number of redraws a single keystroke can trigger, even if it
    /// starts a long-running command whose output never pauses.
    pub fn key_pressed(&mut self, now: Instant) {
        self.last_key = Some(now);
        self.key_frames = TYPING_FRAMES;
    }

    /// A focused pane can answer a key immediately, even when a busy split
    /// has used the regular output budget.
    pub fn pane_output(&mut self, now: Instant, focused: bool) {
        let typing = focused
            && self.key_frames > 0
            && self
                .last_key
                .is_some_and(|at| now.saturating_duration_since(at) < TYPING_WINDOW);
        if typing {
            self.key_frames -= 1;
        }
        self.schedule_output_frame(now, typing);
    }

    /// Schedules the frame that shows output received at `now`: at once when `immediate` (a
    /// keypress's echo), else as the frame budget allows.
    pub fn schedule_output_frame(&mut self, now: Instant, immediate: bool) {
        self.frame_due = Some(if immediate {
            now
        } else {
            next_frame(self.replenished_at, now, self.frame_due)
        });
    }
    /// Records a drawn frame: it shows all output received so far. Only a frame that showed new
    /// output counts against the frame budget; a redraw for a keypress must not delay the output
    /// that keypress provokes.
    pub fn drew(&mut self, at: Instant) {
        self.drawn_at = Some(at);
        if self.frame_due.take().is_some() {
            // Keystrokes bypass the limit. Never charge them more than a
            // full budget or the last update could wait behind every echo.
            let spent = self
                .replenished_at
                .unwrap_or(at)
                .saturating_duration_since(at);
            self.replenished_at = Some(at + (spent + FRAME_INTERVAL).min(FRAME_BUDGET));
        }
    }
}

impl App {
    /// When the pending shortcut popup is due, while prefix mode waits for its next key.
    pub fn hud_deadline(&self) -> Option<Instant> {
        let delay = Duration::from_millis(self.config.which_key_delay_ms);
        match self.mode {
            Mode::Prefix => self.interaction.prefix_at.map(|at| at + delay),
            _ => None,
        }
    }

    /// Whether the shortcut popup shows: prefix mode has lasted at least the configured delay.
    pub fn hud_visible(&self) -> bool {
        self.hud_deadline().is_some_and(|due| Instant::now() >= due)
    }

    /// When the display-panes numbers go away on their own; `None` while they wait for a key.
    pub fn display_deadline(&self) -> Option<Instant> {
        match self.mode {
            Mode::Panes { until } => until,
            _ => None,
        }
    }

    /// Clears the display-panes numbers once their time has passed at `now`.
    pub fn expire_panes(&mut self, now: Instant) {
        if let Mode::Panes { until: Some(until) } = self.mode
            && now >= until
        {
            self.mode = Mode::Normal;
            self.layout.dirty = true;
        }
    }
}

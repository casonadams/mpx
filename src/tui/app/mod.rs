//! The attached TUI: its state, the daemon traffic it applies, input handling and the event loop.

mod daemon;
mod direct;
mod input;
mod layout;
mod log;
mod output;
mod pacing;
mod run;
mod signals;
mod state;

pub use crate::tui::terminal::latest_of_run;
pub use direct::daemon_render_enabled;
pub use log::{ExitReason, LOG_TARGET, attach_summary};
pub use pacing::{
    FRAME_BUDGET, FRAMES_PER_BUDGET, TYPING_FRAMES, TYPING_WINDOW, needs_redraw, next_frame,
};
pub use run::run_tui;
pub use state::{
    App, AppOptions, AttachOpts, Attachment, Chrome, Clipboard, ClockSource, Flow, FramePacing,
    HostTerm, Interaction, Launch, Mode, StatusHits, StreamRx, Subscription, YankState,
};

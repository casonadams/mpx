pub mod ansi;
pub mod app;
pub mod canvas;
pub mod clients;
pub mod copy;
pub mod frame;
pub mod input;
pub mod job;
pub mod keymap;
pub mod labels;
pub mod menu;
pub mod mouse_menu;
pub mod outer;
pub mod overlay;
pub mod panes;
pub mod popup;
pub mod prompt;
pub mod render;
pub mod statusline;
pub mod stream;
pub mod terminal;
pub mod warm;

mod exec;
mod mouse;
#[cfg(unix)]
mod remote;
mod session;
pub mod status;

pub use app::run_tui;
pub use render::Compositor;
pub use terminal::TerminalGuard;

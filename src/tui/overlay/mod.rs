//! Full-screen popups drawn over the panes: agent manager, session/window/pane tree, key help.
pub mod buffer_view;
pub mod client_view;
pub mod help_view;
#[cfg(unix)]
mod hosts;
pub mod nav;
pub mod palette_view;
pub mod text_view;
pub mod tree_view;
pub mod widgets;

use crate::keys::{KeyCode, KeyEvent};
use std::io::{self, Write};
use std::path::Path;

use crate::client::Client;
use crate::command::Command;
use crate::config::Config;
use crate::layout::Rect;
use buffer_view::BufferView;
use client_view::ClientView;
use text_view::TextView;

pub use crate::command::PaletteTab;
pub use buffer_view::buffer_summary;
pub use help_view::HelpView;
pub use palette_view::{PaletteItem, PaletteView};
pub use tree_view::{TreePane, TreeSession, TreeView, TreeWindow};

#[derive(Debug, Clone, PartialEq)]
pub enum OverlayAction {
    None,
    Close,
    /// Close the overlay, then run the commands in order.
    Run(Vec<Command>),
    /// Delete the named paste buffer; the overlay stays open and reloads.
    DeleteBuffer(String),
    #[cfg(unix)]
    Hosts,
    #[cfg(unix)]
    LocalSession,
}

pub struct OverlayCtx<'a> {
    pub client: &'a mut Client,
    pub session: &'a str,
    pub config: &'a Config,
    /// Working directory of the active pane.
    pub cwd: Option<&'a str>,
    /// Directory holding the session sockets, used to discover other sessions.
    pub socket_dir: &'a Path,
    pub remote_endpoint: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelpEntry {
    pub key: String,
    pub command: String,
}

pub enum Overlay {
    Tree(TreeView),
    Help(HelpView),
    Palette(PaletteView),
    Buffers(BufferView),
    Clients(ClientView),
    Text(TextView),
    #[cfg(unix)]
    Hosts(hosts::Hosts),
}

/// Runs `$call` on the view inside `$self`, whichever overlay it is.
macro_rules! each_view {
    ($self:expr, $view:ident => $call:expr) => {
        match $self {
            Overlay::Tree($view) => $call,
            Overlay::Help($view) => $call,
            Overlay::Palette($view) => $call,
            Overlay::Buffers($view) => $call,
            Overlay::Clients($view) => $call,
            Overlay::Text($view) => $call,
            #[cfg(unix)]
            Overlay::Hosts($view) => $call,
        }
    };
}

impl Overlay {
    #[cfg(unix)]
    pub(super) fn hosts(path: std::path::PathBuf, local: bool) -> Self {
        Self::Hosts(hosts::Hosts::new(path, local))
    }

    pub fn tree() -> Self {
        Overlay::Tree(TreeView::default())
    }

    pub fn help(entries: Vec<HelpEntry>) -> Self {
        Overlay::Help(HelpView::new(entries))
    }

    pub fn palette(view: PaletteView) -> Self {
        Overlay::Palette(view)
    }

    /// Read-only text lines in a scrollable box.
    pub fn text(title: impl Into<String>, lines: Vec<String>) -> Self {
        Overlay::Text(TextView::new(title, lines))
    }

    pub fn buffers() -> Self {
        Overlay::Buffers(BufferView::default())
    }

    pub fn clients() -> Self {
        Overlay::Clients(ClientView::default())
    }

    /// Reload data; called on open, once per second while open, and after actions.
    pub async fn refresh(&mut self, ctx: &mut OverlayCtx<'_>) {
        match self {
            Overlay::Tree(view) => view.refresh(ctx).await,
            Overlay::Help(_) => {}
            Overlay::Palette(view) => view.refresh(ctx).await,
            Overlay::Buffers(view) => view.refresh(ctx).await,
            Overlay::Clients(view) => view.refresh(ctx).await,
            Overlay::Text(_) => {}
            #[cfg(unix)]
            Overlay::Hosts(_) => {}
        }
    }

    /// Brings anything that depends on the selection up to date after a key moved it.
    pub async fn follow_selection(&mut self) {
        match self {
            Overlay::Tree(view) => view.follow_selection().await,
            Overlay::Palette(view) => view.follow_selection().await,
            _ => {}
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> OverlayAction {
        if key.code == KeyCode::Char('c') && nav::has_ctrl(key) {
            return OverlayAction::Close;
        }
        each_view!(self, view => view.handle_key(key))
    }

    /// Draw inside `area` (the app passes a centered rect; the overlay draws its own border).
    pub fn render<W: Write>(&self, out: &mut W, area: Rect) -> io::Result<()> {
        each_view!(self, view => view.render(out, area))
    }

    /// The cells `render` draws inside `area`; the rest of `area` is left to what is underneath.
    pub fn footprint(&self, area: Rect) -> Rect {
        match self {
            Overlay::Palette(_) => PaletteView::box_area(area),
            _ => area,
        }
    }
}

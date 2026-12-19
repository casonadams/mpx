use std::io::{self, Write};
use std::path::PathBuf;

use crate::client::Client;
use crate::config::PaneStyle;
use crate::protocol::{DirectRenderTarget, Request, Response};
#[cfg(unix)]
use crate::tui::terminal::TerminalInput;

use super::{App, Mode};

/// Automatic local rendering is limited to platforms with tested PTY support.
/// An explicit override can disable it, or opt in on another Unix host.
pub fn daemon_render_enabled(value: Option<&std::ffi::OsStr>) -> bool {
    match value {
        None => cfg!(any(target_os = "linux", target_os = "macos")),
        Some(v) => cfg!(unix) && v == "1",
    }
}

pub(super) struct DirectDisplay {
    tty: Option<PathBuf>,
    lease: Option<Client>,
}

impl DirectDisplay {
    pub(super) fn new() -> Self {
        let tty = None;
        #[cfg(unix)]
        let tty = if daemon_render_enabled(std::env::var_os("MPX_DAEMON_RENDER").as_deref()) {
            crate::clients::tty_path(libc::STDOUT_FILENO).map(PathBuf::from)
        } else {
            tty
        };
        Self { tty, lease: None }
    }

    pub(super) fn active(&self) -> bool {
        self.lease.is_some()
    }

    #[cfg(unix)]
    pub(super) async fn delegate(&mut self, app: &App, keys: &mut TerminalInput) -> io::Result<()> {
        use crate::keys::{KeyEvent, KeyPolicy};
        let Some(client) = &mut self.lease else {
            return Ok(());
        };
        let terminal = &app.attachment.terminal;
        if !keys.available()
            || terminal.readonly
            || app.repeating()
            || app
                .layout
                .tabs
                .iter()
                .any(|tab| tab.is_active && tab.synchronized)
            || self.tty.as_deref() != Some(std::path::Path::new(&terminal.name))
        {
            return Ok(());
        }
        let allowed: String = (b' '..=b'~')
            .filter(|b| KeyEvent::printable(*b).is_some_and(|key| app.directly_forwarded_key(&key)))
            .map(char::from)
            .collect();
        if allowed.is_empty() {
            return Ok(());
        }
        keys.lend(
            client,
            terminal.created_ms,
            allowed,
            KeyPolicy::of(&app.config),
        )
        .await
    }

    fn eligible(app: &App) -> bool {
        let style = &app.config.style;
        app.remote_host().is_none()
            && matches!(app.mode, Mode::Normal)
            && !app.panes.is_empty()
            && app.marked_rect.is_none()
            && app.parked_copy.is_empty()
            && app.live_message().is_none()
            && app.interaction.border_drag.is_none()
            && !app.config.terminal.set_titles
            && app.outer.sync_since.is_empty()
            && !style.dim_inactive
            && style.active == PaneStyle::default()
            && style.inactive == PaneStyle::default()
            && app
                .panes
                .iter()
                .all(|(_, rect, _)| rect.x == 0 && rect.width == app.viewport.0 && rect.height != 0)
    }

    /// A tick refreshes session metadata. Keep the lease when the only
    /// changing pixels still belong to the daemon. A revoked lease, a new
    /// layout, or a status change needs a proper handoff and a fresh frame.
    pub(super) async fn retain(&mut self, app: &mut App) -> bool {
        let Some(lease) = self.lease.as_mut() else {
            return false;
        };
        if app.panes.len() != 1 || app.rows.status_h > 1 || app.pacing.frame_due.is_some() {
            return false;
        }
        let rows = app.rows;
        let panes = app.panes.clone();
        app.prepare_frame().await
            && app.rows == rows
            && app.panes == panes
            && Self::eligible(app)
            && crate::tui::frame::status_unchanged(app)
            && lease.ping().await.is_ok()
    }

    pub(super) async fn start(&mut self, app: &App) -> io::Result<()> {
        let Some(tty) = self.tty.as_ref() else {
            return Ok(());
        };
        if !Self::eligible(app) {
            return Ok(());
        }
        let Ok(mut client) = Client::connect(&app.endpoint).await else {
            return Ok(());
        };
        let request = Request::DirectRender(DirectRenderTarget {
            tty: tty.clone(),
            size: (app.viewport.0, app.rows.screen_h),
            panes: app.panes.clone(),
        });
        match client.call(request).await.map_err(io::Error::other)? {
            Response::Ok => self.lease = Some(client),
            Response::Error(err) => tracing::debug!(%err, "Using client rendering"),
            response => {
                return Err(io::Error::other(format!(
                    "Unexpected renderer response: {response:?}"
                )));
            }
        }
        Ok(())
    }

    pub(super) async fn stop(&mut self, out: &mut impl Write) -> io::Result<bool> {
        let Some(mut client) = self.lease.take() else {
            return Ok(false);
        };
        client
            .call_ok("StopDirectRender", Request::StopDirectRender)
            .await
            .map_err(io::Error::other)?;
        crate::tui::terminal::reset_display(out)?;
        Ok(true)
    }
}

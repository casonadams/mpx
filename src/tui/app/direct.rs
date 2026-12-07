use std::io::{self, Write};
use std::path::PathBuf;

use crate::client::Client;
use crate::config::PaneStyle;
use crate::protocol::{DirectRenderTarget, Request, Response};

use super::{App, Mode};

pub(super) struct DirectDisplay {
    tty: Option<PathBuf>,
    lease: Option<Client>,
}

impl DirectDisplay {
    pub(super) fn new() -> Self {
        let tty = None;
        #[cfg(unix)]
        let tty = if std::env::var_os("MPX_DAEMON_RENDER").as_deref() == Some("1".as_ref()) {
            crate::clients::tty_path(libc::STDOUT_FILENO).map(PathBuf::from)
        } else {
            tty
        };
        Self { tty, lease: None }
    }

    pub(super) fn active(&self) -> bool {
        self.lease.is_some()
    }

    pub(super) async fn start(&mut self, app: &App) -> io::Result<()> {
        let Some(tty) = self.tty.as_ref() else {
            return Ok(());
        };
        let style = &app.config.style;
        if !matches!(app.mode, Mode::Normal)
            || app.panes.is_empty()
            || !app.parked_copy.is_empty()
            || app.live_message().is_some()
            || app.interaction.border_drag.is_some()
            || app.config.terminal.set_titles
            || !app.outer.sync_since.is_empty()
            || style.dim_inactive
            || style.active != PaneStyle::default()
            || style.inactive != PaneStyle::default()
            || app
                .panes
                .iter()
                .any(|(_, rect, _)| rect.x != 0 || rect.width != app.viewport.0 || rect.height == 0)
        {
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
        // A lease can end partway through a write: cancel the sequence and reset scroll margins.
        out.write_all(b"\x18\x1b\\\x1b[?2026l\x1b[r\x1b[0m")?;
        out.flush()?;
        Ok(true)
    }
}

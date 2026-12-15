//! Let the server draw a single steady local pane. Keep consuming the
//! terminal stream so the TUI can take over immediately for an overlay.
use super::App;
use std::{
    io::{self, Write},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

#[derive(Default)]
pub(super) struct Display {
    socket: Option<Box<dyn crate::ipc::AsyncStream>>,
    attempted: bool,
}

impl Display {
    pub fn active(&self) -> bool {
        self.socket.is_some()
    }

    pub fn changed(&mut self) {
        self.attempted = false;
    }

    /// A refused request waits for a real change before another attempt.
    /// Don't keep trying to reclaim a display another client is using.
    pub async fn wait(&mut self, enabled: bool) -> bool {
        if let Some(socket) = &mut self.socket {
            let _ = socket.read_u8().await;
            self.attempted = true;
            true
        } else if enabled && !self.attempted {
            tokio::time::sleep(Duration::from_millis(35)).await;
            self.attempted = true;
            false
        } else {
            std::future::pending().await
        }
    }

    pub async fn release(&mut self, app: &mut App, out: &mut impl Write) -> io::Result<()> {
        let Some(mut socket) = self.socket.take() else {
            return Ok(());
        };
        let _ = socket.shutdown().await;
        // The server only closes this side. No new input is accepted on it.
        if timeout(Duration::from_secs(1), socket.read_u8())
            .await?
            .is_ok()
        {
            return Err(io::Error::other("unexpected display response"));
        }
        app.canvas.invalidate();
        crate::tui::terminal::reset_display(out)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod local {
    use super::super::{Command, Console};
    use super::{App, AsyncReadExt, AsyncWriteExt, Display, Duration, io, timeout};
    use crate::keys::KeyEvent;
    use crate::rex::{
        display::{PREFIX, Request},
        tui::Mode,
    };
    use crate::tui::terminal::TerminalInput;
    use tokio::sync::oneshot;

    impl Display {
        pub async fn check(&mut self, console: &Console, input: &mut TerminalInput) {
            let app = &console.app;
            if !input.available() || console.pending.is_some() || console.pacing.frame_due.is_some()
            {
                return;
            }
            let Some(req) = request(app) else {
                return;
            };
            let Some(link) = console.links.get(&app.current) else {
                return;
            };
            let (ready, rx) = oneshot::channel();
            let queued = link.sender.send(Command::LocalDisplay {
                session: req.session.clone(),
                block: req.block.clone(),
                ready,
            });
            if queued.is_err() {
                return;
            }
            let Ok(Ok(Some(mut socket))) = timeout(Duration::from_millis(35), rx).await else {
                return;
            };
            let Ok(Ok(true)) = timeout(Duration::from_millis(100), async {
                let header = format!("{PREFIX}{}\r\n\r\n", serde_json::to_string(&req)?);
                socket.write_all(header.as_bytes()).await?;
                io::Result::Ok(socket.read_u8().await? == b'K')
            })
            .await
            else {
                return;
            };
            // A simultaneous focus change can close the socket after K.
            // sendmsg transfers both descriptors with one byte or neither.
            // Once sent, release() must observe EOF before any local drawing.
            if let Ok(Ok(())) =
                timeout(crate::ipc::terminal::TIMEOUT, input.lend_display(&socket)).await
            {
                self.socket = Some(Box::new(socket));
            }
        }
    }
    fn request(app: &App) -> Option<Request> {
        let [pane] = app.board.panes.as_slice() else {
            return None;
        };
        let surface = app.panes.get(&pane.item.id)?;
        let grid = surface.terminal.screen().grid();
        if !pane.focused
            || pane.layer.is_some()
            || pane.display.is_some()
            || app.mode != Mode::Normal
            || !app.online()
            || !app.host_active
            || surface.stopped
            || app.repeating()
            || !app.notice.is_empty()
            || !app.held.is_empty()
            || app.shortcut.active()
            || !app.board.shortcuts.is_empty()
            || app.drag.is_some()
            || app.colors.active_fg.is_some()
            || app.colors.active_bg.is_some()
            || grid.cols != usize::from(app.width)
            || grid.rows + 1 != usize::from(app.height)
        {
            return None;
        }
        let allowed = (b' '..=b'~')
            .filter(|b| {
                KeyEvent::printable(*b).is_some_and(|key| {
                    !app.prefix.matches(&key)
                        && app
                            .tables
                            .lookup(crate::command::Table::Root, &key)
                            .is_none()
                })
            })
            .map(char::from)
            .collect::<String>();
        (!allowed.is_empty()).then(|| Request {
            instance: app.board.identity.instance.clone(),
            client: app.board.client.clone(),
            session: app.board.identity.session.clone(),
            block: pane.item.id.clone(),
            size: (app.width, app.height),
            allowed,
            policy: app.policy,
        })
    }
}

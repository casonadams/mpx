use std::io;
use std::os::fd::RawFd;
use std::time::Duration;

use mpx::client::Client;
use mpx::layout::{Direction, Rect};
use mpx::protocol::{DirectRenderTarget, Request, Response, SplitOpts, WaitCondition};
use mpx::vt::VtScreen;
use portable_pty::{PtySize, native_pty_system};
use tokio::time::{Instant, sleep, timeout};

use super::support::{connect, fresh, pty};

const WIDTH: u16 = 80;
const HEIGHT: u16 = 39;
const PANE_HEIGHT: u16 = 19;
const ECHO: &str =
    "stty -echo; printf ready; while IFS= read -r s; do printf '\\033[H%s\\033[K' \"$s\"; done";

struct Surface {
    screen: VtScreen,
    fd: RawFd,
}

impl Surface {
    fn new(fd: RawFd) -> Self {
        // SAFETY: the fixture keeps the master fd open for the lifetime of Surface.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            assert!(flags >= 0 && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0);
        }
        Self {
            screen: VtScreen::live(WIDTH.into(), HEIGHT.into()),
            fd,
        }
    }

    fn drain(&mut self) {
        let mut buf = [0_u8; 8192];
        loop {
            // SAFETY: fd belongs to the open master and buf is writable for its length.
            let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n < 0 {
                let error = io::Error::last_os_error();
                assert_eq!(error.kind(), io::ErrorKind::WouldBlock, "{error}");
                return;
            }
            if n == 0 {
                return;
            }
            self.screen.feed(&buf[..n as usize]);
        }
    }

    async fn wait_row(&mut self, index: usize, text: &str) {
        let until = Instant::now() + Duration::from_millis(400);
        loop {
            self.drain();
            if self
                .screen
                .snapshot()
                .lines()
                .nth(index)
                .is_some_and(|line| line.trim_end() == text)
            {
                return;
            }
            assert!(
                Instant::now() < until,
                "row {index}: {}",
                self.screen.snapshot()
            );
            sleep(Duration::from_millis(3)).await;
        }
    }

    async fn wait_cursor(&mut self, wanted: (usize, usize)) {
        let until = Instant::now() + Duration::from_millis(400);
        loop {
            self.drain();
            let cursor = self.screen.grid().cursor;
            if !self.screen.sync_output() && (cursor.x, cursor.y) == wanted {
                return;
            }
            assert!(
                Instant::now() < until,
                "cursor is at {:?}",
                (cursor.x, cursor.y)
            );
            sleep(Duration::from_millis(3)).await;
        }
    }
}

async fn wait_text(client: &mut Client, pane: &str, text: &str) {
    assert!(
        client
            .wait(
                pane,
                WaitCondition::Match {
                    pattern: text.into()
                },
                Some(500)
            )
            .await
            .unwrap()
            .satisfied
    );
}

#[tokio::test]
async fn daemon_paints_stacked_panes_and_stops_writing_before_handoff() {
    timeout(Duration::from_secs(2), async {
        let (daemon, mut client) = fresh().await;
        client
            .spawn(pty("upper", "/bin/sh", &["-c", ECHO]))
            .await
            .unwrap();
        client
            .split(SplitOpts {
                target: Some("upper".into()),
                spawn: pty("lower", "/bin/sh", &["-c", ECHO]),
                direction: Direction::Vertical,
                percent: None,
                focus: false,
                keep_zoom: false,
            })
            .await
            .unwrap();
        for name in ["upper", "lower"] {
            wait_text(&mut client, name, "ready").await;
            client.resize_pane(name, WIDTH, PANE_HEIGHT).await.unwrap();
        }
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: HEIGHT,
                cols: WIDTH,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut surface = Surface::new(pty.master.as_raw_fd().unwrap());
        let mut target = DirectRenderTarget {
            tty: pty.master.tty_name().unwrap(),
            size: (WIDTH, HEIGHT),
            panes: vec![
                ("upper".into(), Rect::new(0, 0, WIDTH, PANE_HEIGHT), true),
                (
                    "lower".into(),
                    Rect::new(0, PANE_HEIGHT + 1, WIDTH, PANE_HEIGHT),
                    false,
                ),
            ],
        };
        let mut lease = connect(&daemon.endpoint).await;
        lease
            .call_ok("DirectRender", Request::DirectRender(target.clone()))
            .await
            .unwrap();
        let mut other = connect(&daemon.endpoint).await;
        assert!(matches!(
            other
                .call(Request::DirectRender(target.clone()))
                .await
                .unwrap(),
            Response::Error(_)
        ));
        client.send_input("upper", "UPPER\n").await.unwrap();
        client.send_input("lower", "LOWER\n").await.unwrap();
        surface.wait_row(0, "UPPER").await;
        surface.wait_row(20, "LOWER").await;
        surface.wait_cursor((5, 0)).await;
        lease
            .call_ok("StopDirectRender", Request::StopDirectRender)
            .await
            .unwrap();
        client.send_input("lower", "AFTER-STOP\n").await.unwrap();
        wait_text(&mut client, "lower", "AFTER-STOP").await;
        surface.drain();
        assert!(!surface.screen.snapshot().contains("AFTER-STOP"));
        target.panes[0].2 = false;
        target.panes[1].2 = true;
        let mut resumed = connect(&daemon.endpoint).await;
        resumed
            .call_ok("DirectRender", Request::DirectRender(target))
            .await
            .unwrap();
        surface.wait_row(20, "AFTER-STOP").await;
        surface.wait_cursor((10, 20)).await;
        resumed
            .call_ok("StopDirectRender", Request::StopDirectRender)
            .await
            .unwrap();
        for name in ["upper", "lower"] {
            client.kill(name).await.unwrap();
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn rejected_targets_do_not_write_to_a_file_or_prepare_partial_frames() {
    timeout(Duration::from_secs(2), async {
        let (daemon, mut client) = fresh().await;
        client
            .spawn(pty("upper", "/bin/sh", &["-c", ECHO]))
            .await
            .unwrap();
        wait_text(&mut client, "upper", "ready").await;
        client
            .resize_pane("upper", WIDTH, PANE_HEIGHT)
            .await
            .unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"untouched").unwrap();
        let upper = ("upper".into(), Rect::new(0, 0, WIDTH, PANE_HEIGHT), true);
        let mut target = DirectRenderTarget {
            tty: file.path().into(),
            size: (WIDTH, HEIGHT),
            panes: vec![upper],
        };
        let mut rejected = connect(&daemon.endpoint).await;
        assert!(matches!(
            rejected
                .call(Request::DirectRender(target.clone()))
                .await
                .unwrap(),
            Response::Error(_)
        ));
        assert_eq!(std::fs::read(file.path()).unwrap(), b"untouched");
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: HEIGHT,
                cols: WIDTH,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut surface = Surface::new(pty.master.as_raw_fd().unwrap());
        target.tty = pty.master.tty_name().unwrap();
        target.panes.push((
            "missing".into(),
            Rect::new(0, 20, WIDTH, PANE_HEIGHT),
            false,
        ));
        let mut rejected = connect(&daemon.endpoint).await;
        assert!(matches!(
            rejected.call(Request::DirectRender(target)).await.unwrap(),
            Response::Error(_)
        ));
        surface.drain();
        assert!(surface.screen.snapshot().trim().is_empty());
        client.kill("upper").await.unwrap();
    })
    .await
    .unwrap();
}

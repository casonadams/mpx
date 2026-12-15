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
const ECHO: &str = r#"
stty -echo
printf ready
while IFS= read -r s; do
    if [ "$s" = LOG ]; then
        i=0
        while [ "$i" -lt 2048 ]; do
            printf 'item %04d  processing batch of records for the current workspace\n' "$i"
            i=$((i + 1))
        done
        printf done
    else
        printf '\033[H%s\033[K' "$s"
    fi
done
"#;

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
            .satisfied,
        "waiting for {text} in {pane}, got {:?}",
        client.screen(pane).await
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
        lease.ping().await.unwrap();
        client.send_input("upper", "UPPER\n").await.unwrap();
        client.send_input("lower", "LOWER\n").await.unwrap();
        surface.wait_row(0, "UPPER").await;
        surface.wait_row(20, "LOWER").await;
        surface.wait_cursor((5, 0)).await;
        // Both panes must paint the end of the burst even if the last read
        // came in before the next frame and there's never another write.
        for name in ["upper", "lower"] {
            client.send_input(name, "LOG\n").await.unwrap();
        }
        for last in [18, 38] {
            surface.wait_row(last, "done").await;
            surface
                .wait_row(
                    last - 1,
                    "item 2047  processing batch of records for the current workspace",
                )
                .await;
        }
        surface.wait_cursor((4, 18)).await;
        client
            .send_input("upper", "\x1b[?2026hINCOMPLETE\n")
            .await
            .unwrap();
        wait_text(&mut client, "upper", "INCOMPLETE").await;
        surface.drain();
        assert!(!surface.screen.snapshot().contains("INCOMPLETE"));
        client
            .send_input("upper", "\x1b[?2026lCOMPLETE\n")
            .await
            .unwrap();
        surface.wait_row(0, "COMPLETE").await;
        surface.wait_cursor((8, 0)).await;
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
        // Another client can change the PTY size. This revokes the
        // complete lease, but the original client can still hand it back.
        client
            .resize_pane("lower", WIDTH - 1, PANE_HEIGHT)
            .await
            .unwrap();
        assert!(resumed.ping().await.is_err());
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

#[test]
fn terminal_dimensions_follow_the_output_descriptor() {
    use mpx::tui::terminal::{cell_of, size_of};
    use std::os::fd::{AsFd, BorrowedFd};
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 29,
            cols: 93,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    // SAFETY: the master is live through both calls.
    let borrowed = unsafe { BorrowedFd::borrow_raw(pty.master.as_raw_fd().unwrap()) };
    assert_eq!(size_of(borrowed), Some((93, 29)));
    assert_eq!(cell_of(borrowed), None);
    pty.master
        .resize(PtySize {
            rows: 21,
            cols: 65,
            pixel_width: 647,
            pixel_height: 421,
        })
        .unwrap();
    assert_eq!(size_of(borrowed), Some((65, 21)));
    assert_eq!(cell_of(borrowed), Some((10, 20)));
    let f = tempfile::tempfile().unwrap();
    assert_eq!(size_of(f.as_fd()), None);
}

#[tokio::test]
async fn keyboard_belongs_to_one_client_and_returns_at_the_first_unhandled_read() {
    use mpx::{config::Config, keys::KeyPolicy, protocol::ClientInfo};
    use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use tokio::io::AsyncReadExt;
    timeout(Duration::from_millis(1700), async {
        let (daemon, mut client) = fresh().await;
        client
            .spawn(pty(
                "echo",
                "/bin/sh",
                &["-c", "stty raw -echo; printf ready; exec cat"],
            ))
            .await
            .unwrap();
        wait_text(&mut client, "echo", "ready").await;
        let size = PtySize {
            rows: PANE_HEIGHT,
            cols: WIDTH,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pty = native_pty_system().openpty(size).unwrap();
        let path = pty.master.tty_name().unwrap();
        let mut writer = pty.master.take_writer().unwrap();
        let mut input = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(&path)
            .unwrap();
        let mut attrs = tcgetattr(&input).unwrap();
        let cooked = attrs.clone();
        attrs.make_raw();
        tcsetattr(&input, OptionalActions::Now, &attrs).unwrap();
        let info = ClientInfo {
            name: path.to_string_lossy().into_owned(),
            width: WIDTH,
            height: PANE_HEIGHT,
            created_ms: 33,
            ..Default::default()
        };
        let _events = super::clients::attach(&daemon.endpoint, info, false, false).await;
        assert_eq!(super::clients::await_clients(&mut client, 1).await.len(), 1);
        client
            .resize_pane("echo", WIDTH, PANE_HEIGHT)
            .await
            .unwrap();
        let mut lease = connect(&daemon.endpoint).await;
        let target = DirectRenderTarget {
            tty: path.clone(),
            size: (WIDTH, PANE_HEIGHT),
            panes: vec![("echo".into(), Rect::new(0, 0, WIDTH, PANE_HEIGHT), true)],
        };
        lease
            .call_ok("DirectRender", Request::DirectRender(target))
            .await
            .unwrap();
        let policy = KeyPolicy::of(&Config::default());
        let other = native_pty_system().openpty(size).unwrap();
        let wrong = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(other.master.tty_name().unwrap())
            .unwrap();
        tcsetattr(&wrong, OptionalActions::Now, &attrs).unwrap();
        assert!(
            lease
                .direct_keys(&wrong, 33, "abc".into(), policy)
                .await
                .unwrap()
                .is_none()
        );
        lease.ping().await.unwrap();
        let mut fallback = lease
            .direct_keys(&input, 33, "abc".into(), policy)
            .await
            .unwrap()
            .unwrap();
        writer.write_all(b"abc").unwrap();
        wait_text(&mut client, "echo", "readyabc").await;
        client.input_off(Some("echo"), true).await.unwrap();
        writer.write_all(b"b").unwrap();
        writer.write_all(b"\x02d").unwrap();
        let mut held = Vec::new();
        fallback.read_to_end(&mut held).await.unwrap();
        assert!(held == b"b\x02d" || held == b"\x02d");
        client.input_off(Some("echo"), false).await.unwrap();
        // A new attachment can use the same device name as a departed one.
        let mut stale = lease
            .direct_keys(&input, 32, "abc".into(), policy)
            .await
            .unwrap()
            .unwrap();
        writer.write_all(b"c").unwrap();
        held.clear();
        stale.read_to_end(&mut held).await.unwrap();
        assert_eq!(held, b"c");
        let mut current = lease
            .direct_keys(&input, 33, "abc".into(), policy)
            .await
            .unwrap()
            .unwrap();
        client.synchronize(None, Some(true)).await.unwrap();
        writer.write_all(b"b").unwrap();
        held.clear();
        current.read_to_end(&mut held).await.unwrap();
        assert_eq!(held, b"b");
        client.synchronize(None, Some(false)).await.unwrap();
        // A terminal can return to shell mode before the lease's
        // socket closes. The line belongs to the shell in that case.
        let mut stopped = lease
            .direct_keys(&input, 33, "abc".into(), policy)
            .await
            .unwrap()
            .unwrap();
        tcsetattr(&input, OptionalActions::Now, &cooked).unwrap();
        writer.write_all(b"b\n").unwrap();
        assert_eq!(stopped.read(&mut [0; 2]).await.unwrap(), 0);
        let mut shell = [0; 2];
        input.read_exact(&mut shell).unwrap();
        assert_eq!(shell, *b"b\n");
        tcsetattr(&input, OptionalActions::Now, &attrs).unwrap();
        let mut last = lease
            .direct_keys(&input, 33, "abc".into(), policy)
            .await
            .unwrap()
            .unwrap();
        writer.write_all(b"a").unwrap();
        wait_text(&mut client, "echo", "readyabca").await;
        lease
            .call_ok("StopDirectRender", Request::StopDirectRender)
            .await
            .unwrap();
        assert_eq!(last.read(&mut [0; 1]).await.unwrap(), 0);
        writer.write_all(b"c").unwrap();
        let mut byte = [0];
        input.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"c");
        client.kill("echo").await.unwrap();
    })
    .await
    .unwrap();
}

//! Typed keys, pastes, focus reports and the prefix key reaching the active pane.
use mpx::keys::{Event, KeyCode};

use mpx::config::{Config, TerminalOptions};

use super::support::{ECHO, Harness, MAIN, wait_for};

fn bracketed_paste_script() -> String {
    format!(r"printf '\033[?2004h'; {ECHO}")
}

fn focus_script() -> String {
    format!(r"printf '\033[?1004h'; {ECHO}")
}

/// Moves focus to the next pane with the prefix key and draws the frame that reports it.
async fn next_pane(h: &mut Harness) {
    h.prefixed_char('o').await;
    h.frame().await;
}

/// Waits for `MAIN` to ask for focus reports; the first frame then reports focus-in, as the
/// pane's modes arrive with its screen.
async fn first_focus_in(h: &mut Harness) {
    h.until("focus events requested", |app| {
        app.modes_of(MAIN).focus_events
    })
    .await;
    wait_for(&mut h.probe, MAIN, "\x1b[I").await;
}

#[tokio::test]
async fn typed_keys_reach_the_active_pane() {
    let mut h = Harness::idle().await;
    h.type_str("hi").await;
    h.key(KeyCode::Enter).await;
    let logs = wait_for(&mut h.probe, MAIN, "hi\r").await;
    assert!(logs.ends_with("hi\r"));
}

#[tokio::test]
async fn paste_is_bracketed_only_for_panes_that_enabled_it() {
    let mut h = Harness::start_split(Config::default(), &bracketed_paste_script()).await;
    h.until("bracketed paste enabled", |app| {
        app.modes_of(MAIN).bracketed_paste
    })
    .await;

    h.event(Event::Paste("hello".into())).await;
    wait_for(&mut h.probe, MAIN, "\x1b[200~hello\x1b[201~").await;

    next_pane(&mut h).await;
    assert_eq!(h.app.active_pane, "plain");
    h.event(Event::Paste("world".into())).await;
    let logs = wait_for(&mut h.probe, "plain", "world").await;
    assert!(!logs.contains("200~"), "plain pane gets raw text");
}

#[tokio::test]
async fn focus_reports_reach_only_panes_that_requested_them() {
    let config = Config {
        terminal: TerminalOptions {
            focus_events: true,
            ..TerminalOptions::default()
        },
        ..Config::default()
    };
    let mut h = Harness::start_split(config, &focus_script()).await;
    first_focus_in(&mut h).await;

    next_pane(&mut h).await;
    wait_for(&mut h.probe, MAIN, "\x1b[I\x1b[O").await;

    h.event(Event::FocusGained).await;
    next_pane(&mut h).await;
    wait_for(&mut h.probe, MAIN, "\x1b[I\x1b[O\x1b[I").await;

    h.event(Event::FocusLost).await;
    let logs = wait_for(&mut h.probe, MAIN, "\x1b[I\x1b[O\x1b[I\x1b[O").await;
    assert_eq!(logs.matches("\x1b[I").count(), 2, "focus-in on each return");
    let plain = h.logs("plain").await;
    assert!(!plain.contains("\x1b[I") && !plain.contains("\x1b[O"));
}

#[tokio::test]
async fn pane_focus_reports_without_focus_events_but_the_terminals_focus_does_not() {
    let mut h = Harness::start_split(Config::default(), &focus_script()).await;
    first_focus_in(&mut h).await;
    for terminal_focus in [Event::FocusGained, Event::FocusLost] {
        h.event(terminal_focus).await;
    }
    next_pane(&mut h).await;
    let logs = wait_for(&mut h.probe, MAIN, "\x1b[I\x1b[O").await;
    assert_eq!(
        logs.matches("\x1b[I").count(),
        1,
        "the terminal's focus is not forwarded"
    );
}

#[tokio::test]
async fn prefix_twice_sends_the_prefix_byte() {
    let mut h = Harness::idle().await;
    h.ctrl('b').await;
    h.ctrl('b').await;
    wait_for(&mut h.probe, MAIN, "\x02").await;
}

#[tokio::test]
async fn focus_reports_survive_output_beyond_what_the_log_keeps() {
    use super::support::{SESSION, Sandbox, connect, window_opts};
    use mpx::buffer::RING_CAPACITY;
    use tokio::time::{Duration, Instant, sleep, timeout_at};

    async fn wait_since(probe: &mut mpx::client::Client, from: u64, suffix: &str) -> u64 {
        loop {
            let (text, next) = probe.logs(MAIN, None, false, Some(from)).await.unwrap();
            if text.ends_with(suffix) {
                return next;
            }
            sleep(Duration::from_millis(5)).await;
        }
    }

    let mut config = Config::default();
    config.terminal.focus_events = true;
    config.session.scrollback_lines = 1;
    // Raw mode bypasses PTY output processing for the NUL padding. The two
    // newlines let the ring evict the focus sequence with one line retained.
    let padding = RING_CAPACITY / 4096;
    let script = format!(
        r"stty raw -echo && printf '\033[?1004h\n\n' && dd if=/dev/zero bs=4096 count={padding} 2>/dev/null && printf READY && exec cat"
    );
    let ready = (b"\x1b[?1004h\n\n".len() + padding * 4096 + b"READY".len()) as u64;
    let deadline = Instant::now() + Duration::from_millis(1800);
    let (sandbox, mut probe) = timeout_at(deadline, async {
        let sandbox = Sandbox::new();
        sandbox.serve(SESSION, &config).await;
        let mut probe = connect(&sandbox.endpoint(SESSION)).await;
        probe.new_window(window_opts(MAIN, &script)).await.unwrap();
        while probe.terminal_position(MAIN).await.unwrap().next < ready {
            sleep(Duration::from_millis(5)).await;
        }
        (sandbox, probe)
    })
    .await
    .expect("pane did not finish writing the scrollback flood");

    timeout_at(deadline, async {
        let position = probe.terminal_position(MAIN).await.unwrap();
        assert!(position.oldest >= b"\x1b[?1004h".len() as u64);

        let mut h = Harness::attach(sandbox, SESSION, config).await;
        h.frame().await;
        assert!(h.app.modes_of(MAIN).focus_events);
        wait_since(&mut probe, ready, "\x1b[I").await;
    })
    .await
    .expect("pane did not echo focus-in after attach");
}

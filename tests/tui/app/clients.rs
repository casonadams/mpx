//! Clients of a session as the app sees them: `attach -r` keeps keys out of the panes, and the
//! `choose-client` picker detaches the client it highlights.
use std::time::Duration;

use mpx::keys::KeyCode;
use tokio::time::{Instant, sleep, timeout};

use mpx::client::Client;
use mpx::config::Config;
use mpx::protocol::{ClientInfo, StreamEvent};
use mpx::tui::app::{AttachOpts, attach_summary};

#[test]
fn the_attach_summary_names_the_build_terminal_and_session_size() {
    assert_eq!(
        attach_summary(
            "0.4.0",
            Some("ghostty"),
            Some("xterm-ghostty"),
            (200, 50),
            3,
            7
        ),
        "attached: mpx 0.4.0, terminal ghostty (TERM=xterm-ghostty), 200x50, 3 windows, 7 panes"
    );
    assert_eq!(
        attach_summary("0.4.0", None, None, (80, 24), 1, 1),
        "attached: mpx 0.4.0, terminal unknown (TERM=unset), 80x24, 1 windows, 1 panes"
    );
}

use super::support::{ECHO, Harness, MAIN, SESSION, SIZE, open_app, run_line, wait_for};

const WAIT: Duration = Duration::from_secs(2);

/// The session's clients once there are `count` of them (bounded; the caller checks the result).
async fn await_clients(probe: &mut Client, count: usize) -> Vec<ClientInfo> {
    let deadline = Instant::now() + WAIT;
    loop {
        let clients = probe.list_clients().await.expect("list clients");
        if clients.len() == count || Instant::now() >= deadline {
            return clients;
        }
        sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn input_reports_activity_once_a_second_and_at_once_after_focus_returns() {
    let mut h = Harness::idle().await;
    let activity = async |probe: &mut Client| {
        let clients = await_clients(probe, 1).await;
        clients.first().expect("this client").activity_ms
    };
    h.key(KeyCode::Char('a')).await;
    let first = activity(&mut h.probe).await;
    sleep(Duration::from_millis(20)).await;
    h.key(KeyCode::Char('b')).await;
    assert_eq!(
        activity(&mut h.probe).await,
        first,
        "a key soon after needs no report"
    );

    h.event(mpx::keys::Event::FocusGained).await;
    sleep(Duration::from_millis(20)).await;
    h.key(KeyCode::Char('c')).await;
    assert!(
        activity(&mut h.probe).await > first,
        "the first key after the terminal regains focus is reported"
    );
}

#[tokio::test]
async fn a_read_only_client_sends_no_keys_to_the_panes() {
    use super::support::{Sandbox, connect, window_opts};

    timeout(Duration::from_millis(1800), async {
        let config = Config::default();
        let sandbox = Sandbox::new();
        sandbox.serve(SESSION, &config).await;
        let mut seed = connect(&sandbox.endpoint(SESSION)).await;
        // A pipe captures the exact input without ConPTY echo or a redraw on attach.
        let mut window = window_opts(MAIN, "exec cat");
        window.spawn.pty = false;
        seed.new_window(window).await.expect("cat pane");
        let attach = AttachOpts {
            read_only: true,
            ..AttachOpts::default()
        };
        let mut h = Harness::attach_with(sandbox, SESSION, config, attach, None).await;
        h.frame().await;
        assert_eq!(h.app.active_pane, MAIN);

        h.type_str("hidden").await;
        h.key(KeyCode::Enter).await;
        // The probe's marker must be the first input, including any stray Enter.
        h.probe.send_input(MAIN, "marker\n").await.expect("marker");
        let logs = wait_for(&mut h.probe, MAIN, "marker").await;
        assert_eq!(logs.trim_end_matches(['\r', '\n']), "marker");
    })
    .await
    .expect("read-only client input check");
}

#[tokio::test]
async fn a_read_only_client_is_refused_commands_that_change_the_session() {
    let attach = AttachOpts {
        read_only: true,
        ..AttachOpts::default()
    };
    let mut h = Harness::start_with(Config::default(), ECHO, attach, None).await;
    h.frame().await;

    let said = run_line(&mut h, "new-window").await;
    assert!(said.contains("read-only client"), "{said}");
    assert_eq!(h.windows().await.len(), 1);
}

#[tokio::test]
async fn choose_client_lists_every_client_and_detaches_the_highlighted_one() {
    let mut h = Harness::idle().await;
    let (_other, mut other_events) = open_app(
        &h.sandbox,
        SESSION,
        Config::default(),
        AttachOpts::default(),
        Some("other-client".into()),
        SIZE,
    )
    .await;
    await_clients(&mut h.probe, 2).await;

    h.command("choose-client").await;
    let frame = h.frame().await;
    assert!(frame.contains("Clients"), "{frame}");
    assert!(frame.contains("other-client"), "{frame}");

    // `/` filters the list to the other client; Enter ends the filter, the next Enter detaches it.
    h.key(KeyCode::Char('/')).await;
    for c in "other-client".chars() {
        h.key(KeyCode::Char(c)).await;
    }
    h.key(KeyCode::Enter).await;
    h.key(KeyCode::Enter).await;

    let detached = timeout(WAIT, async {
        loop {
            match other_events.recv().await {
                Some((_, StreamEvent::Detached)) => return true,
                Some(_) => continue,
                None => return false,
            }
        }
    })
    .await;
    assert_eq!(detached, Ok(true));
    let left = await_clients(&mut h.probe, 1).await;
    assert_eq!(left.len(), 1);
    assert_ne!(left[0].name, "other-client");
}

#[test]
fn an_exit_the_terminal_forced_is_logged_as_a_warning_with_its_cause() {
    use mpx::tui::app::ExitReason;
    use tracing::Level;

    let cases = [
        (ExitReason::Left, Level::INFO, "detached"),
        (
            ExitReason::NothingLeft,
            Level::INFO,
            "no panes left to show",
        ),
        (
            ExitReason::InputClosed,
            Level::WARN,
            "terminal input ended (connection or window gone)",
        ),
        (
            ExitReason::TerminalGone(std::io::ErrorKind::BrokenPipe.into()),
            Level::WARN,
            "writing to the terminal failed: broken pipe",
        ),
        (
            ExitReason::Signal("SIGHUP"),
            Level::WARN,
            "stopped by SIGHUP",
        ),
    ];
    for (reason, level, text) in cases {
        assert_eq!(reason.level(), level, "{reason:?}");
        assert_eq!(reason.to_string(), text);
    }
}

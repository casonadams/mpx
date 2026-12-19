//! After the daemon reports the app lagged (its queue overflowed and events were dropped), each
//! shown pane catches up on what it missed.
use mpx::keys::KeyCode;
use mpx::protocol::StreamEvent;
use mpx::session_log::SessionLog;

use super::support::{Harness, MAIN, wait_for};

/// Sends `text` to the main pane and lets the daemon echo it, but drops the events that carry it,
/// as an overflowing queue does, then reports the lag.
async fn lose_then_lag(h: &mut Harness, text: &str) {
    h.probe.send_input(MAIN, text).await.expect("send");
    wait_for(&mut h.probe, MAIN, text.trim_end()).await;
    while h.rx.try_recv().is_ok() {}
    h.app.apply_event(StreamEvent::Lagged).await;
}

fn screen(h: &Harness) -> String {
    h.app
        .vt
        .get(MAIN)
        .map(|vt| vt.snapshot())
        .unwrap_or_default()
}

/// An idle app whose session log is `path`, its first frame drawn.
async fn logging_to(path: std::path::PathBuf) -> Harness {
    let mut h = Harness::idle().await;
    h.app.log = Some(SessionLog::new(path));
    h.frame().await;
    h
}

#[tokio::test]
async fn scrollback_uses_the_terminal_size_not_the_requested_viewport() {
    let mut h = Harness::idle().await;
    h.frame().await;
    let requested = h.app.pane_dims[MAIN];
    let effective = (40, 10);
    h.probe
        .resize_pane(MAIN, effective.0, effective.1)
        .await
        .expect("resize");
    h.app.load_scrollback(MAIN).await;
    let grid = h.app.vt[MAIN].grid();
    assert_eq!((grid.cols, grid.rows), (40, 10));
    assert_eq!(h.app.pane_dims[MAIN], requested);

    h.app.on_tick().await;
    h.frame().await;
    assert_eq!(h.probe.status(MAIN).await.unwrap().size, Some(effective));
    assert_eq!(h.app.pane_dims[MAIN], requested);
}

#[tokio::test]
async fn a_lag_is_recorded_in_the_session_log() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = logging_to(dir.path().join("daemon.log")).await;
    lose_then_lag(&mut h, "LOGGED\r").await;
    let logged = std::fs::read_to_string(dir.path().join("daemon.log")).unwrap();
    assert!(
        logged.contains("INFO mpx::tui: missed output (lagged): caught up 1 panes in"),
        "{logged}"
    );
}

#[tokio::test]
async fn a_session_log_that_cannot_be_written_is_reported_once_and_given_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = logging_to(dir.path().join("gone").join("daemon.log")).await;
    lose_then_lag(&mut h, "ONE\r").await;
    lose_then_lag(&mut h, "TWO\r").await;
    assert!(h.app.log.is_none());
    let reports = h
        .app
        .chrome
        .message_log
        .iter()
        .filter(|m| m.starts_with("session log:"))
        .count();
    assert_eq!(reports, 1, "{:?}", h.app.chrome.message_log);
}

#[tokio::test]
async fn output_lost_to_a_lag_is_shown_after_it() {
    let mut h = Harness::idle().await;
    h.frame().await;
    lose_then_lag(&mut h, "LOST-OUT\r").await;
    assert!(screen(&h).contains("LOST-OUT"), "{}", screen(&h));
    assert!(
        h.app.vt[MAIN].grid().history_limit == 0,
        "a live pane stays without scrollback"
    );
}

#[tokio::test]
async fn a_lag_leaves_a_copy_mode_view_as_it_was_entered() {
    let mut h = Harness::idle().await;
    h.frame().await;
    h.prefixed_char('[').await;
    lose_then_lag(&mut h, "DURING-COPY\r").await;
    assert!(
        !screen(&h).contains("DURING-COPY"),
        "copy mode shows the pane as it was entered"
    );
    h.key(KeyCode::Char('q')).await;
    h.frame().await;
    assert!(screen(&h).contains("DURING-COPY"), "leaving it catches up");
}

#[tokio::test]
async fn a_respawn_lost_to_a_lag_shows_the_new_process() {
    let mut h = Harness::idle().await;
    h.frame().await;
    h.emit(MAIN, &"old output\r".repeat(20), "old output").await;
    h.prefixed_char(':').await;
    h.type_str("respawn-pane -k sh -c 'printf AGAIN; exec cat'")
        .await;
    h.key(KeyCode::Enter).await;
    wait_for(&mut h.probe, MAIN, "AGAIN").await;
    while h.rx.try_recv().is_ok() {}
    h.app.apply_event(StreamEvent::Lagged).await;
    h.frame().await;
    assert!(screen(&h).contains("AGAIN"), "{}", screen(&h));
    assert!(!screen(&h).contains("old output"), "{}", screen(&h));
}

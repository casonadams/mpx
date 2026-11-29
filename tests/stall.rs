use std::time::Duration;

use mpx::Request;
use mpx::protocol::{NodeRequest, WindowRequest};
use mpx::session_log::SessionLog;
use mpx::stall::{
    SLOW_STEP, Watchdog, WatchdogTimes, debug_head, is_slow, record_if_slow, slow_message,
    watchdog_report_due,
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn steps_from_the_threshold_up_are_slow() {
    for (took, slow) in [
        (ms(0), false),
        (SLOW_STEP - ms(1), false),
        (SLOW_STEP, true),
        (ms(5_000), true),
    ] {
        assert_eq!(is_slow(took), slow, "{took:?}");
    }
    assert_eq!(
        slow_message("tui handling a key", ms(812)),
        "slow: tui handling a key took 812ms"
    );
}

#[test]
fn a_request_is_named_by_its_variants_and_never_by_its_data() {
    let send = Request::Node(NodeRequest::Send {
        name: "pane".into(),
        data: "hunter2".into(),
    });
    assert_eq!(debug_head(&send), "Node(Send");
    assert_eq!(
        debug_head(&Request::Window(WindowRequest::Next)),
        "Window(Next"
    );
    assert_eq!(debug_head(&Request::Ping), "Ping");
}

#[test]
fn only_slow_steps_reach_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let log = SessionLog::new(dir.path().join("daemon.log"));

    record_if_slow(&log, "mpx::tui", "tui tick", ms(3)).unwrap();
    assert!(!log.path().exists(), "a quick step writes nothing");

    record_if_slow(&log, "mpx::tui", "tui handling a key", ms(300)).unwrap();
    let text = std::fs::read_to_string(log.path()).unwrap();
    assert!(
        text.ends_with("  WARN mpx::tui: slow: tui handling a key took 300ms\n"),
        "{text}"
    );
}

#[test]
fn a_running_step_is_reported_first_after_a_while_then_at_each_interval() {
    let times = WatchdogTimes {
        first: ms(2_000),
        every: ms(5_000),
    };
    for (running, reported, due) in [
        (ms(1_999), None, false),
        (ms(2_000), None, true),
        (ms(6_999), Some(ms(2_000)), false),
        (ms(7_000), Some(ms(2_000)), true),
    ] {
        assert_eq!(
            watchdog_report_due(times, running, reported),
            due,
            "running {running:?}, reported at {reported:?}"
        );
    }
}

#[test]
fn the_watchdog_logs_a_step_while_it_is_still_running_and_not_after_it_ends() {
    let dir = tempfile::tempdir().unwrap();
    let log = SessionLog::new(dir.path().join("daemon.log"));
    let times = WatchdogTimes {
        first: ms(50),
        every: ms(60_000),
    };
    let watchdog = Watchdog::start(log.clone(), "mpx::tui", times);

    watchdog.enter("tui handling a key");
    let deadline = std::time::Instant::now() + Duration::from_secs(1);
    while !std::fs::read_to_string(log.path()).is_ok_and(|t| t.contains("stalled")) {
        assert!(
            std::time::Instant::now() < deadline,
            "no report while stalled"
        );
        std::thread::sleep(ms(10));
    }
    watchdog.leave();
    watchdog.enter("tui tick");
    watchdog.leave();
    std::thread::sleep(ms(250));

    let text = std::fs::read_to_string(log.path()).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.contains("WARN mpx::tui: stalled: still in tui handling a key after"),
        "{text}"
    );
}

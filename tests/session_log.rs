use mpx::session_log::{SessionLog, enabled_log_path, log_path, rotate_if_full, rotated_path};
use tracing::Level;

#[test]
fn entries_are_appended_in_the_daemons_line_format() {
    let dir = tempfile::tempdir().unwrap();
    let log = SessionLog::new(log_path(dir.path()));
    std::fs::write(log.path(), "earlier line\n").unwrap();

    log.append(Level::INFO, "mpx::tui", "attached").unwrap();
    log.append(Level::ERROR, "mpx::panic", "thread 'main' panicked")
        .unwrap();

    let text = std::fs::read_to_string(log.path()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "earlier line");
    assert!(lines[1].ends_with("Z  INFO mpx::tui: attached"), "{text}");
    assert!(
        lines[2].ends_with("Z ERROR mpx::panic: thread 'main' panicked"),
        "{text}"
    );
}

#[test]
fn a_full_log_moves_aside_and_the_next_entry_starts_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let log = SessionLog::with_max_bytes(log_path(dir.path()), 100);
    std::fs::write(rotated_path(log.path()), "oldest\n").unwrap();
    std::fs::write(log.path(), "x".repeat(100)).unwrap();

    log.append(Level::WARN, "mpx::tui", "after the cap")
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(rotated_path(log.path())).unwrap(),
        "x".repeat(100),
        "the full log replaces the one rotated before"
    );
    let fresh = std::fs::read_to_string(log.path()).unwrap();
    assert_eq!(fresh.lines().count(), 1, "{fresh}");
    assert!(fresh.contains("after the cap"), "{fresh}");
}

#[test]
fn only_a_log_at_its_cap_rotates() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_path(dir.path());
    assert!(!rotate_if_full(&path, 10).unwrap(), "no log yet");
    std::fs::write(&path, "123456789").unwrap();
    assert!(!rotate_if_full(&path, 10).unwrap(), "under the cap");
    std::fs::write(&path, "1234567890").unwrap();
    assert!(rotate_if_full(&path, 10).unwrap(), "at the cap");
    assert!(!path.exists());
    assert_eq!(rotated_path(&path), dir.path().join("daemon.log.1"));
}

#[test]
fn tracing_events_written_through_the_log_are_appended_whole() {
    let dir = tempfile::tempdir().unwrap();
    let log = SessionLog::new(log_path(dir.path()));
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        tracing::warn!("slow: session request Node(Send took 400ms");
    });
    let text = std::fs::read_to_string(log.path()).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.contains(" WARN session_log: slow: session request Node(Send took 400ms"),
        "{text}"
    );
}

#[test]
fn the_session_log_is_used_only_when_logging_is_configured() {
    let dir = tempfile::tempdir().unwrap();
    let off = mpx::config::Config::parse("").unwrap();
    let on = mpx::config::Config::parse("logging = true\n").unwrap();

    assert_eq!(enabled_log_path(off.logging, dir.path()), None);
    assert_eq!(
        enabled_log_path(on.logging, dir.path()),
        Some(log_path(dir.path()))
    );
}

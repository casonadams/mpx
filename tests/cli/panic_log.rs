use mpx::cli::panic_log::install_panic_log;
use mpx::session_log::{SessionLog, log_path};

#[test]
fn a_panic_is_appended_to_the_session_log_with_its_message_and_backtrace() {
    let dir = tempfile::tempdir().expect("temp dir");
    let log = SessionLog::new(log_path(dir.path()));
    std::fs::write(log.path(), "earlier line\n").expect("seed log");
    install_panic_log(log.clone(), false);
    let result = std::thread::Builder::new()
        .name("crashy".into())
        .spawn(|| panic!("scrollback exploded"))
        .expect("spawn")
        .join();
    assert!(result.is_err());
    let text = std::fs::read_to_string(log.path()).expect("log");
    assert!(text.starts_with("earlier line\n"), "{text}");
    assert!(text.contains("ERROR mpx::panic: thread 'crashy'"), "{text}");
    assert!(text.contains("scrollback exploded"), "{text}");
    assert!(text.contains("install_panic_log"), "{text}");
}

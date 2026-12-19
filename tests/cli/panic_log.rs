use mpx::cli::panic_log::install_panic_log;
use mpx::session_log::{SessionLog, log_path};

#[tokio::test]
async fn a_panic_is_appended_to_the_session_log_with_its_message_and_backtrace() {
    const CHILD_DIR: &str = "MPX_PANIC_TEST_DIR";
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        install_panic_log(SessionLog::new(log_path(dir.as_ref())), false);
        let crash = std::thread::Builder::new()
            .name("crashy".into())
            .spawn(|| panic!("scrollback exploded"))
            .expect("spawn")
            .join();
        assert!(crash.is_err());
        return;
    }
    let dir = tempfile::tempdir().expect("temp dir");
    let path = log_path(dir.path());
    std::fs::write(&path, "earlier line\n").expect("seed log");
    let module = module_path!().split_once("::").unwrap().1;
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            &format!(
                "{module}::a_panic_is_appended_to_the_session_log_with_its_message_and_backtrace"
            ),
        ])
        .env(CHILD_DIR, dir.path())
        .kill_on_drop(true);
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), child.output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = std::fs::read_to_string(path).expect("log");
    assert!(text.starts_with("earlier line\n"), "{text}");
    assert!(text.contains("ERROR mpx::panic: thread 'crashy'"), "{text}");
    assert!(text.contains("scrollback exploded"), "{text}");
    assert!(text.contains("install_panic_log"), "{text}");
}

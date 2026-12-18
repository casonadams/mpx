//! A real local attach, including the outer terminal's query replies and
//! the interactive event loop. Both PTYs and the daemon are private.
use super::fixture::{Fixture, run_command};
use mpx::{
    node::{
        Process, SpawnSpec,
        pacing::{Inflight, Pacing},
        pane::PaneMsg,
        pty::PtyNode,
    },
    vt::VtScreen,
};
use std::{sync::Arc, time::Duration};

fn echo() -> Fixture {
    let fx = Fixture::start();
    let cwd = fx.path().to_str().unwrap();
    assert_eq!(
        run_command(
            &fx,
            &[
                "new-window",
                "-c",
                cwd,
                "-n",
                "echo",
                "--pty",
                "--",
                "/bin/sh",
                "-c",
                "stty raw -echo; printf READY; exec cat"
            ]
        ),
        0
    );
    fx
}

fn exercise(fx: &Fixture, command: &[&str], actions: &[(&str, &[u8])]) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_millis(1850),
            drive_until(
                fx.path(),
                fx.argv(command).into_iter().skip(1).collect(),
                actions,
            ),
        )
        .await
        .unwrap();
    });
}

#[test]
fn active_pane_receives_keys_and_paste_then_survives_detach() {
    let fx = echo();
    exercise(
        &fx,
        &["attach"],
        &[
            ("READY", b"-key"),
            ("READY-key", b"-two"),
            ("READY-key-two", b"-3\x1b[200~-paste\x1b[201~"),
            ("READY-key-two-3-paste", b"\x02d"),
        ],
    );
    assert!(fx.logs("echo").contains("READY-key-two-3-paste"));
}

#[test]
fn printable_root_binding_detaches_after_plain_input_in_the_same_read() {
    let fx = echo();
    std::fs::write(fx.config_path(), "[bind_root]\nx = 'detach-client'\n").unwrap();
    exercise(
        &fx,
        &["attach"],
        &[("READY", b"a"), ("READYa", b"b"), ("READYab", b"cx")],
    );
    let log = fx.query(|mut client| async move {
        client.send_input("echo", "/done").await.unwrap();
        tokio::time::timeout(Duration::from_millis(1500), async {
            loop {
                let (log, _) = client.logs("echo", None, false, None).await.unwrap();
                if log.ends_with("/done") {
                    break log;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("pane did not echo the post-detach marker")
    });
    assert!(log.ends_with("READYabc/done"), "{log:?}");
}

#[test]
fn read_only_attachment_cannot_type_directly_into_a_pane() {
    let fx = echo();
    exercise(
        &fx,
        &["attach", "-r"],
        &[("READY", b"abc\x1b[200~paste\x1b[201~\x02d")],
    );
    assert!(fx.logs("echo").ends_with("READY"));
}

pub(super) async fn drive(root: &std::path::Path, args: Vec<String>) {
    drive_until(
        root,
        args,
        &[
            ("READY", b"-key\x1b[200~-paste\x1b[201~"),
            ("READY-key-paste", b"\x02d"),
        ],
    )
    .await;
}

pub(super) async fn drive_until(
    root: &std::path::Path,
    args: Vec<String>,
    actions: &[(&str, &[u8])],
) -> (mpx::keys::TermModes, VtScreen) {
    drive_after(root, args, actions, Duration::ZERO).await
}

/// Pausing between gestures lets the same fixture exercise the server's
/// idle display handoff as well as bursts through the regular TUI.
pub(super) async fn drive_after(
    root: &std::path::Path,
    args: Vec<String>,
    actions: &[(&str, &[u8])],
    pause: Duration,
) -> (mpx::keys::TermModes, VtScreen) {
    let cwd = root.to_string_lossy().into_owned();
    // SSH fixtures supply the entire command path. An unexpected lookup
    // must never reach the actual SSH client.
    let path = if root.join("ssh").is_file() {
        &cwd
    } else {
        "/usr/bin:/bin"
    };
    let env = [
        ("TERM", "xterm-256color"),
        ("SHELL", "/bin/sh"),
        ("PATH", path),
        ("TMPDIR", &cwd),
        ("HOME", &cwd),
        ("XDG_RUNTIME_DIR", &cwd),
        ("XDG_CONFIG_HOME", &cwd),
        ("XDG_STATE_HOME", &cwd),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let app = root.join("mpx-test-cli");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_mpx"), &app).unwrap();
    let spec = SpawnSpec {
        cell: None,
        name: "outer".into(),
        id: 1,
        command: app.to_str().unwrap().to_owned(),
        args,
        cwd: Some(cwd),
        env,
        // Keep the instrumented child in the parent's coverage report.
        env_remove: std::env::vars_os()
            .filter_map(|(key, _)| key.into_string().ok())
            .filter(|k| k != "LLVM_PROFILE_FILE")
            .collect(),
        term: "xterm-256color".into(),
        scrollback: 1000,
        restored: Vec::new(),
        size: (78, 20),
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let inflight = Arc::new(Inflight::default());
    let child = PtyNode::spawn(&spec, tx, Arc::new(Pacing::default()), inflight.clone()).unwrap();
    let mut screen = VtScreen::new(78, 20);
    let mut stage = 0;
    let mut initial = None;
    loop {
        let msg = tokio::time::timeout(Duration::from_millis(1700), rx.recv())
            .await
            .unwrap_or_else(|_| panic!("attach stopped at stage {stage}: {}", screen.snapshot()));
        match msg.unwrap() {
            PaneMsg::Output(bytes) => {
                inflight.done();
                screen.feed(&bytes);
                for reply in screen.take_responses() {
                    child.send_input(&reply).unwrap();
                }
                let text = screen.snapshot();
                if let Some((prompt, input)) = actions.get(stage)
                    && text.contains(*prompt)
                {
                    initial.get_or_insert(screen.modes());
                    if !pause.is_zero() {
                        tokio::time::sleep(pause).await;
                    }
                    child.send_input(input).unwrap();
                    stage += 1;
                }
            }
            PaneMsg::Exited(code) => {
                assert_eq!(code, Some(0), "{}", screen.snapshot());
                assert_eq!(stage, actions.len());
                return (initial.expect("no input sent"), screen);
            }
            _ => (),
        }
    }
}

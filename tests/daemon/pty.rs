use mpx::node::{
    Process, SpawnSpec,
    pacing::{Inflight, Pacing},
    pane::PaneMsg,
    pty::PtyNode,
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

fn start(
    dir: &tempfile::TempDir,
    command: &str,
) -> (PtyNode, Arc<Inflight>, mpsc::UnboundedReceiver<PaneMsg>) {
    let path = dir.path().to_str().unwrap();
    let spec = SpawnSpec {
        cell: Some((9, 17)),
        name: "process".into(),
        id: 1,
        command: "/bin/sh".into(),
        args: vec!["-c".into(), command.into()],
        cwd: Some(path.into()),
        env: vec![
            ("HOME".into(), path.into()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ],
        env_remove: Vec::new(),
        term: "xterm-256color".into(),
        scrollback: 1000,
        restored: Vec::new(),
        size: (72, 24),
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let inflight = Arc::new(Inflight::default());
    let child = PtyNode::spawn(&spec, tx, Arc::new(Pacing::default()), inflight.clone()).unwrap();
    (child, inflight, rx)
}

fn pixel_dimensions(path: &str) -> (u16, u16) {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let slave = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(path)
        .unwrap();
    let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
    // SAFETY: this descriptor belongs to our test PTY. The kernel fills
    // the complete winsize structure on a successful query.
    let size = unsafe {
        assert_eq!(
            libc::ioctl(slave.as_raw_fd(), libc::TIOCGWINSZ, size.as_mut_ptr()),
            0
        );
        size.assume_init()
    };
    (size.ws_xpixel, size.ws_ypixel)
}

#[tokio::test]
async fn child_owns_the_controlling_tty_until_exit_and_sees_resizes() {
    let script = r#"tty; stty size </dev/tty; echo ready; read word; printf '<%s>' "$word"; stty size </dev/tty"#;
    timeout(Duration::from_millis(1500), async {
        let dir = tempfile::tempdir().unwrap();
        let (child, inflight, mut rx) = start(&dir, script);
        let term = child.terminal();
        let mut output = String::new();
        let mut ready = false;
        loop {
            match rx.recv().await.unwrap() {
                PaneMsg::Output(chunk) => {
                    inflight.done();
                    output.push_str(&String::from_utf8_lossy(&chunk));
                    if !ready && output.contains("ready") {
                        assert!(output.contains(&term.tty_name().unwrap()), "{output}");
                        assert!(output.contains("24 72"), "{output}");
                        assert_eq!(term.foreground_pid(), child.pid());
                        assert_eq!(term.input_mode(), Some((true, true, true)));
                        let tty = term.tty_name().unwrap();
                        assert_eq!(pixel_dimensions(&tty), (648, 408));
                        term.resize(96, 32, Some((10, 20)));
                        assert_eq!(pixel_dimensions(&tty), (960, 640));
                        term.resize(96, 32, Some((11, 21)));
                        assert_eq!(pixel_dimensions(&tty), (1056, 672));
                        child.send_input(b"new-size\r").unwrap();
                        ready = true;
                    }
                }
                PaneMsg::Exited(code) => {
                    assert_eq!(code, Some(0), "{output}");
                    break;
                }
                _ => (),
            }
        }
        assert!(output.contains("<new-size>32 96"), "{output}");
        while term.foreground_pid().is_some() {
            tokio::task::yield_now().await
        }
        assert!(term.input_mode().is_none());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn bulk_output_keeps_the_prompt_and_final_partial_line_in_order() {
    timeout(Duration::from_millis(1500), async {
        let dir = tempfile::tempdir().unwrap();
        let block: Vec<_> = (0..=255u8).cycle().take(96 * 1024 + 7).collect();
        std::fs::write(dir.path().join("bulk"), &block).unwrap();
        let command = r#"
            stty -echo -opost
            cat bulk
            printf 'next?'
            read answer
            i=0
            while [ "$i" -lt 2048 ]; do
                printf '%s\n' "$i"
                i=$((i + 1))
            done
            cat bulk
            printf '<%s>' "$answer"
        "#;
        let (child, inflight, mut rx) = start(&dir, command);
        let mut expected = block.clone();
        expected.extend_from_slice(b"next?");
        let mut seen = Vec::new();
        let mut answered = false;
        loop {
            match rx.recv().await.unwrap() {
                PaneMsg::Output(chunk) => {
                    inflight.done();
                    seen.extend(chunk);
                    if !answered && seen.len() >= expected.len() {
                        assert!(seen == expected, "bulk output or prompt changed");
                        child.send_input(b"continue\n").unwrap();
                        answered = true;
                        for line in 0..2048 {
                            expected.extend(format!("{line}\n").bytes());
                        }
                        expected.extend_from_slice(&block);
                        expected.extend_from_slice(b"<continue>");
                    }
                }
                PaneMsg::Exited(code) => {
                    assert_eq!(code, Some(0));
                    break;
                }
                _ => (),
            }
        }
        assert!(answered);
        assert_eq!(seen.len(), expected.len(), "lost output before exit");
        assert!(
            seen == expected,
            "PTY bytes changed or arrived out of order"
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn typing_never_overtakes_a_partially_written_paste() {
    timeout(Duration::from_millis(1600), async {
        let dir = tempfile::tempdir().unwrap();
        let (child, inflight, mut rx) = start(&dir, "stty raw -echo; printf ready; exec cat");
        let mut output = Vec::new();
        let mut expected = b"ready".to_vec();
        let paste = b"0123456789abcdef".repeat(8192);
        let mut sent = false;
        loop {
            match rx.recv().await.unwrap() {
                PaneMsg::Output(chunk) => {
                    inflight.done();
                    output.extend(chunk);
                    if !sent && output.len() >= expected.len() {
                        assert_eq!(output, expected);
                        for data in [b"<".as_slice(), &paste, b">", b"!", b""] {
                            child.send_input(data).unwrap();
                            expected.extend_from_slice(data);
                        }
                        sent = true;
                    }
                    if sent && output.len() >= expected.len() {
                        assert!(output == expected, "paste or following keys out of order");
                        child.kill().unwrap();
                    }
                }
                PaneMsg::Exited(_) => break,
                _ => (),
            }
        }
        assert!(sent && output == expected, "incomplete paste");
        assert!(child.send_input(b"more").is_err());
    })
    .await
    .unwrap();
}

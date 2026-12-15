use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mpx::node::actor::{PaneActor, scrollback_save_due};
use mpx::node::input_gate::InputGate;
use mpx::node::pane::{LogQuery, PaneCtx, PaneMsg, PaneNotice, PaneQuery};
use mpx::node::sink::Sink;
use mpx::node::waits::Cond;
use mpx::node::{NodeError, Process, SpawnSpec};
use mpx::protocol::{StreamEvent, WaitCondition, WaitOutcome};
use tokio::sync::oneshot;

#[derive(Default)]
struct FakeProcess {
    pid: Option<u32>,
    input: Arc<Mutex<Vec<u8>>>,
    kills: Arc<AtomicUsize>,
}

impl Process for FakeProcess {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn send_input(&self, data: &[u8]) -> Result<(), NodeError> {
        self.input.lock().unwrap().extend_from_slice(data);
        Ok(())
    }

    fn kill(&self) -> Result<(), NodeError> {
        self.kills.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct Pane {
    actor: PaneActor,
    input: Arc<Mutex<Vec<u8>>>,
    kills: Arc<AtomicUsize>,
    notices: Arc<Mutex<Vec<PaneNotice>>>,
    relay: Arc<AtomicBool>,
}

fn pane_with(pid: Option<u32>) -> Pane {
    pane_restoring(pid, Vec::new())
}

fn pane_restoring(pid: Option<u32>, restored: Vec<u8>) -> Pane {
    let process = FakeProcess {
        pid,
        ..FakeProcess::default()
    };
    let (input, kills) = (Arc::clone(&process.input), Arc::clone(&process.kills));
    let relay = Arc::new(AtomicBool::new(false));
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&notices);
    let ctx = PaneCtx {
        notify: Arc::new(move |notice| sink.lock().unwrap().push(notice)),
        relay: Arc::clone(&relay),
        pacing: Arc::default(),
    };
    let spec = SpawnSpec {
        cell: None,
        name: "pane".to_string(),
        id: 1,
        command: "sh".to_string(),
        args: Vec::new(),
        cwd: None,
        env: Vec::new(),
        env_remove: Vec::new(),
        term: "xterm-256color".to_string(),
        scrollback: 100_000,
        restored,
        size: (80, 24),
    };
    Pane {
        actor: PaneActor::new(&spec, Box::new(process), None, ctx),
        input,
        kills,
        notices,
        relay,
    }
}

fn plain() -> Pane {
    pane_with(None)
}

fn output(bytes: &[u8]) -> PaneMsg {
    PaneMsg::Output(bytes.to_vec())
}

fn subscribe(p: &mut Pane, since: Option<u64>) -> tokio::sync::mpsc::Receiver<StreamEvent> {
    let (sink, rx) = Sink::channel(None);
    let (reply, ack) = oneshot::channel();
    p.actor.handle(PaneMsg::Subscribe { since, sink, reply });
    assert!(ack.blocking_recv().is_ok());
    rx
}

fn wait_msg(
    cond: WaitCondition,
    timeout: Option<Duration>,
) -> (PaneMsg, oneshot::Receiver<WaitOutcome>) {
    let (reply, rx) = oneshot::channel();
    let cond = Cond::from_condition(cond).expect("valid condition");
    (
        PaneMsg::Wait {
            cond,
            timeout,
            reply,
        },
        rx,
    )
}

fn outputs(rx: &mut tokio::sync::mpsc::Receiver<StreamEvent>) -> Vec<(String, u64, u64)> {
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|event| match event {
            StreamEvent::Output {
                data, offset, next, ..
            } => Some((data.to_string(), offset, next)),
            _ => None,
        })
        .collect()
}

#[test]
fn subscriber_receives_contiguous_offsets_across_split_utf8() {
    let mut p = plain();
    let mut rx = subscribe(&mut p, None);
    p.actor.handle(output(b"hello "));
    p.actor.handle(output(b"world"));
    p.actor.handle(output(&[0xC3]));
    p.actor.handle(output(&[0xA9]));
    p.actor.handle(output(b"!"));
    assert_eq!(
        outputs(&mut rx),
        vec![
            ("hello ".to_string(), 0, 6),
            ("world".to_string(), 6, 11),
            ("é".to_string(), 11, 13),
            ("!".to_string(), 13, 14),
        ]
    );
}

/// What a reader of pane `p`'s log since `since` gets: the text and the offset to resume from.
fn logs_since(p: &mut Pane, since: u64) -> (String, u64) {
    let (reply, rx) = oneshot::channel();
    let query = LogQuery {
        tail: None,
        plain: false,
        since: Some(since),
        until: None,
    };
    p.actor
        .handle(PaneMsg::Query(PaneQuery::Logs { query, reply }));
    rx.blocking_recv().expect("logs reply")
}

fn keyframe_next(p: &mut Pane) -> u64 {
    keyframe(p).1
}

fn keyframe(p: &mut Pane) -> (String, u64, (u16, u16)) {
    let (reply, rx) = oneshot::channel();
    p.actor.handle(PaneMsg::Query(PaneQuery::Keyframe(reply)));
    rx.blocking_recv().expect("keyframe reply")
}

fn resize(p: &mut Pane, cols: u16, rows: u16) {
    let (reply, rx) = oneshot::channel();
    p.actor.handle(PaneMsg::Resize {
        cols,
        rows,
        source: None,
        reply,
    });
    rx.blocking_recv().expect("resize reply").expect("resized");
}

#[test]
fn resizes_that_keep_the_width_and_pull_nothing_back_do_not_replay_the_log() {
    let mut p = plain();
    let lines: String = (0..80_000).map(|i| format!("line {i:06}\r\n")).collect();
    let fed = std::time::Instant::now();
    p.actor.handle(output(lines.as_bytes()));
    let parse = fed.elapsed();

    let resized = std::time::Instant::now();
    for rows in (14..24).rev() {
        resize(&mut p, 80, rows);
    }
    let resizes = resized.elapsed();
    assert!(
        resizes < parse / 2,
        "ten shrinks took {resizes:?}, parsing the log once {parse:?}"
    );
    let (screen, _, size) = keyframe(&mut p);
    assert_eq!(size, (80, 14));
    assert!(
        screen.contains("line 079999"),
        "the newest line stays on screen"
    );
}

#[test]
fn a_read_while_a_character_is_split_stops_before_it_and_the_rest_continues_from_there() {
    let mut p = plain();
    let mut rx = subscribe(&mut p, None);
    p.actor.handle(output(b"ab\xE2\x82"));
    assert_eq!(logs_since(&mut p, 0), ("ab".to_string(), 2));
    assert_eq!(
        keyframe_next(&mut p),
        2,
        "a keyframe is current to the same offset"
    );
    p.actor.handle(output(b"\xACc"));
    assert_eq!(logs_since(&mut p, 2), ("\u{20AC}c".to_string(), 6));
    assert_eq!(
        outputs(&mut rx),
        vec![("ab".to_string(), 0, 2), ("\u{20AC}c".to_string(), 2, 6)],
        "events and reads split the log at the same offsets"
    );
}

#[test]
fn subscriber_since_replays_from_offset_then_continues_live() {
    let mut p = plain();
    p.actor.handle(output(b"abcdef"));
    let mut rx = subscribe(&mut p, Some(2));
    p.actor.handle(output(b"gh"));
    assert_eq!(
        outputs(&mut rx),
        vec![("cdef".to_string(), 2, 6), ("gh".to_string(), 6, 8)]
    );
}

#[test]
fn exit_reaches_subscribers() {
    let mut p = plain();
    let mut rx = subscribe(&mut p, None);
    p.actor.handle(PaneMsg::Exited(Some(0)));

    let events: Vec<StreamEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(matches!(
        events.as_slice(),
        [StreamEvent::Exit { code: Some(0), .. }]
    ));
    assert!(matches!(
        p.notices.lock().unwrap().as_slice(),
        [PaneNotice::Exited { code: Some(0), .. }]
    ));
}

fn match_after(chunks: &[&[u8]], pattern: &str) -> Option<String> {
    let mut p = plain();
    let (msg, mut rx) = wait_msg(
        WaitCondition::Match {
            pattern: pattern.to_string(),
        },
        None,
    );
    p.actor.handle(msg);
    for chunk in chunks {
        p.actor.handle(output(chunk));
    }
    rx.try_recv().ok().and_then(|outcome| outcome.matched)
}

#[test]
fn match_wait_resolves_only_on_the_output_that_matches() {
    assert_eq!(match_after(&[b"not yet"], "ready"), None);
    assert_eq!(
        match_after(&[b"not yet", b"ready now"], "ready").as_deref(),
        Some("ready")
    );
}

#[test]
fn match_wait_searches_only_the_recent_output() {
    let filler = vec![b'x'; 600 * 1024];
    assert_eq!(
        match_after(&[b"start", &filler, b"end"], "(?s)start.*end"),
        None
    );
    assert!(match_after(&[b"start", &filler[..1000], b"end"], "(?s)start.*end").is_some());
}

#[test]
fn match_wait_sees_through_escapes_and_characters_split_across_chunks() {
    let chunks: [&[u8]; 6] = [b"re", b"\x1b[3", b"1mad", b"y \xC3", b"\xA9\x1b", b"[0m!"];
    assert_eq!(
        match_after(&chunks, "ready é!").as_deref(),
        Some("ready é!")
    );
}

#[test]
fn match_wait_tracks_prompts_completed_or_repainted_after_registration() {
    for (before, after, expected) in [
        ("ready", "abc", "readyabc"),
        ("count: 00", "\x1b[2D42", "count: 42"),
        ("line", "\r\nnext", "line\nnext"),
    ] {
        let mut p = plain();
        p.actor.handle(output(before.as_bytes()));
        let (msg, mut rx) = wait_msg(
            WaitCondition::Match {
                pattern: expected.into(),
            },
            None,
        );
        p.actor.handle(msg);
        assert!(rx.try_recv().is_err());
        p.actor.handle(output(after.as_bytes()));
        assert_eq!(rx.try_recv().unwrap().matched.as_deref(), Some(expected));
    }
}

#[test]
fn match_wait_is_satisfied_by_what_the_screen_already_shows() {
    let mut p = plain();
    p.actor.handle(output(b"before"));
    let (msg, mut rx) = wait_msg(
        WaitCondition::Match {
            pattern: "before".to_string(),
        },
        None,
    );
    p.actor.handle(msg);
    assert!(rx.try_recv().expect("resolved at once").satisfied);
}

#[test]
fn every_subscriber_and_the_session_receive_each_output() {
    let mut p = plain();
    p.relay.store(true, Ordering::SeqCst);
    let mut first = subscribe(&mut p, None);
    let mut second = subscribe(&mut p, None);
    p.actor.handle(output(b"abc"));
    let expected = vec![("abc".to_string(), 0, 3)];
    assert_eq!(outputs(&mut first), expected);
    assert_eq!(outputs(&mut second), expected);
    assert!(matches!(
        p.notices.lock().unwrap().as_slice(),
        [PaneNotice::Event(StreamEvent::Output { data, .. })] if &**data == "abc"
    ));
}

#[test]
fn terminal_query_is_answered_on_the_process_input() {
    let mut p = plain();
    p.actor.handle(output(b"\x1b[c"));
    assert!(
        p.input.lock().unwrap().starts_with(b"\x1b[?"),
        "device attributes answered"
    );
}

fn unsaved_with(p: &mut Pane, force: bool) -> Option<(Vec<u8>, (u16, u16))> {
    let (reply, rx) = oneshot::channel();
    p.actor.handle(PaneMsg::Query(PaneQuery::UnsavedScrollback {
        force,
        reply,
    }));
    rx.blocking_recv().expect("scrollback reply")
}

fn unsaved(p: &mut Pane) -> Option<(Vec<u8>, (u16, u16))> {
    unsaved_with(p, true)
}

#[test]
fn a_little_new_output_waits_to_be_saved_unless_forced() {
    let mut p = plain();
    p.actor.handle(output(&vec![b'x'; 80 * 1024]));
    assert!(unsaved_with(&mut p, false).is_some(), "all of it is new");
    p.actor.handle(output(b"a little"));
    assert_eq!(unsaved_with(&mut p, false), None);
    assert!(unsaved_with(&mut p, true).is_some(), "forced at shutdown");
    p.actor.handle(output(&vec![b'y'; 20 * 1024]));
    assert!(unsaved_with(&mut p, false).is_some(), "enough has arrived");
    assert_eq!(unsaved_with(&mut p, true), None, "nothing new since");
}

#[test]
fn scrollback_is_due_after_enough_output_or_enough_time() {
    assert!(!scrollback_save_due(1, 80_000, 1_000));
    assert!(scrollback_save_due(10_000, 80_000, 0));
    assert!(scrollback_save_due(1, 80_000, 30_000));
    assert!(
        scrollback_save_due(5, 5, 0),
        "a short log is always cheap to save"
    );
}

#[test]
fn restored_scrollback_comes_before_the_output_and_is_handed_out_to_save_until_saved() {
    let mut p = pane_restoring(None, b"before\r\n".to_vec());
    p.actor.handle(output(b"after"));
    let (screen, next, size) = keyframe(&mut p);
    assert!(
        screen.contains("before") && screen.contains("after"),
        "{screen}"
    );
    assert_eq!(next, 13, "restored bytes take the first offsets");

    assert_eq!(unsaved(&mut p), Some((b"before\r\nafter".to_vec(), size)));
    assert_eq!(unsaved(&mut p), None, "nothing new since");
    p.actor.handle(output(b"!"));
    assert_eq!(unsaved(&mut p), Some((b"before\r\nafter!".to_vec(), size)));
}

#[test]
fn kill_is_answered_when_the_process_exits() {
    let mut p = plain();
    let (reply, mut done) = oneshot::channel();
    p.actor.handle(PaneMsg::Kill { reply });
    assert_eq!(p.kills.load(Ordering::SeqCst), 1);
    assert!(done.try_recv().is_err(), "still running");
    p.actor.handle(PaneMsg::Exited(None));
    assert!(done.try_recv().is_ok());

    let (reply, mut again) = oneshot::channel();
    p.actor.handle(PaneMsg::Kill { reply });
    assert!(again.try_recv().is_ok(), "exited pane answers at once");
    assert_eq!(p.kills.load(Ordering::SeqCst), 1, "no second kill");
}

#[test]
fn held_input_waits_for_the_first_output_and_follows_its_replies() {
    let mut p = plain();
    p.actor = p.actor.with_input_gate(InputGate::new(true));
    let (reply, mut sent) = oneshot::channel();
    p.actor.handle(PaneMsg::Input {
        build: Box::new(|_| b"typed".to_vec()),
        reply,
    });
    assert!(sent.try_recv().unwrap().is_ok(), "held input is accepted");
    assert!(
        p.input.lock().unwrap().is_empty(),
        "nothing reaches the program yet"
    );

    p.actor.handle(output(b"\x1b[6n"));
    assert_eq!(
        p.input.lock().unwrap().as_slice(),
        b"\x1b[1;1Rtyped",
        "the cursor report first, then what was typed"
    );
    let (reply, _sent) = oneshot::channel();
    p.actor.handle(PaneMsg::Input {
        build: Box::new(|_| b"!".to_vec()),
        reply,
    });
    assert_eq!(p.input.lock().unwrap().as_slice(), b"\x1b[1;1Rtyped!");
}

#[test]
fn input_to_an_exited_pane_is_refused() {
    let mut p = plain();
    p.actor.handle(PaneMsg::Exited(Some(0)));
    let (reply, mut sent) = oneshot::channel();
    p.actor.handle(PaneMsg::Input {
        build: Box::new(|_| b"late".to_vec()),
        reply,
    });
    assert!(sent.try_recv().unwrap().is_err());
    assert!(p.input.lock().unwrap().is_empty());
}

#[test]
fn the_log_holds_the_lines_the_scrollback_limit_asks_for_beyond_the_byte_floor() {
    let mut p = plain();
    let line = format!("{}\n", "x".repeat(99));
    for _ in 0..30_000 {
        p.actor.handle(output(line.as_bytes()));
    }
    let (reply, rx) = oneshot::channel();
    let query = LogQuery {
        since: Some(0),
        ..LogQuery::default()
    };
    p.actor
        .handle(PaneMsg::Query(PaneQuery::Logs { query, reply }));
    let (text, _) = rx.blocking_recv().expect("log");
    assert_eq!(
        text.matches('\n').count(),
        30_000,
        "3 MB of lines, past the 2 MB floor"
    );
}

fn restored_terminal(p: &mut Pane) -> Box<mpx::vt::VtScreen> {
    let (reply, rx) = oneshot::channel();
    p.actor.handle(PaneMsg::Query(PaneQuery::TerminalSnapshot {
        cell: (9, 16),
        reply,
    }));
    let (data, _) = rx.blocking_recv().expect("terminal checkpoint");
    let (term, remainder) = mpx::rex::snapshot::Decoder::default()
        .push(data.into())
        .unwrap()
        .unwrap();
    assert!(remainder.is_empty());
    term
}

#[test]
fn rotating_a_shared_phone_replays_absolute_rows_at_the_height_the_program_used() {
    let mut p = plain();
    resize(&mut p, 80, 60);
    for y in 1..=60 {
        p.actor
            .handle(output(format!("\x1b[{y};1Hrow-{y:02}").as_bytes()));
    }
    p.actor.handle(output(b"\r\nfirst\r\nsecond"));
    let original = restored_terminal(&mut p);
    assert_eq!(original.grid().history_len(), 2);
    resize(&mut p, 106, 32);
    let landscape = restored_terminal(&mut p);
    assert_eq!(landscape.grid().history_len(), 30);
    for n in 0..62 {
        assert_eq!(landscape.grid().line_text(n), original.grid().line_text(n))
    }
    p.actor.handle(output(b"\r\nthird"));
    resize(&mut p, 92, 27);
    resize(&mut p, 88, 23);
    resize(&mut p, 43, 59);
    let portrait = restored_terminal(&mut p);
    let grid = portrait.grid();
    assert_eq!((grid.cols, grid.rows, grid.history_len()), (43, 59, 4));
    assert_eq!(grid.line_text(0).as_deref(), Some("row-01"));
    assert_eq!(grid.line_text(59).as_deref(), Some("row-60"));
    assert_eq!(grid.line_text(62).as_deref(), Some("third"));
    assert_eq!(grid.cursor.y, 58);
}

#[test]
fn many_height_changes_do_not_duplicate_bytes_or_forget_the_latest_line() {
    let mut p = plain();
    for n in 0..130 {
        resize(&mut p, 80, 15 + n % 3);
        p.actor.handle(output(format!("\r\nentry-{n}").as_bytes()));
    }
    let t = restored_terminal(&mut p);
    let g = t.grid();
    let entries = (0..g.history_len() + g.rows)
        .filter_map(|i| g.line_text(i))
        .filter(|s| s.starts_with("entry-"))
        .collect::<Vec<_>>();
    assert_eq!(
        entries,
        (0..130).map(|i| format!("entry-{i}")).collect::<Vec<_>>()
    );
    assert!(keyframe(&mut p).0.contains("entry-129"));
}

#[test]
fn an_attach_in_the_middle_of_a_vt_command_continues_it_once() {
    use mpx::vt::VtScreen;
    for (left, right) in [
        (b"ready\x1b[3\x073;4".as_slice(), b"mY".as_slice()),
        (b"ready\x1b[3;12", b"Horbit"),
        (b"ready\x1b", b"[2J\x1b[Hnext"),
        (b"ready\x1b(", b"0qqq\x1b(B"),
        (b"ready\x1b]2;new ", b"title\x07X"),
        (b"ready\x1b]2;ok\x1b", b"\\X"),
        (b"ready\xf0\x9f", b"\x98\x80!"),
    ] {
        let mut original = VtScreen::new(80, 24);
        original.feed(left);
        original.feed(right);
        let mut p = plain();
        p.actor.handle(output(left));
        let (frame, next, _) = keyframe(&mut p);
        let mut local = VtScreen::new(80, 24);
        local.feed(frame.as_bytes());
        let mut phone = restored_terminal(&mut p);
        p.actor.handle(output(right));
        let (tail, _) = logs_since(&mut p, next);
        for view in [&mut local, phone.as_mut()] {
            view.feed(tail.as_bytes());
            assert!(view.take_alerts().is_empty());
            assert_eq!(view.grid().cursor, original.grid().cursor, "{left:?}");
            assert!(
                view.grid()
                    .screen_lines()
                    .eq(original.grid().screen_lines()),
                "{left:?}"
            );
        }
    }
}

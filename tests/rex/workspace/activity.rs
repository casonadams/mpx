use super::*;
use mpx::rex::{
    CREATOR,
    workspace::{Activity, Progress},
};
use std::time::Instant;

#[test]
fn snapshots_reconcile_queued_and_delayed_status_events_and_exits() {
    let mut board = Board::bootstrap(&reply(), None).unwrap();
    let mut activity = Activity::default();
    activity.sync(&board);
    let now = Instant::now();
    let event = |name: &str, payload: Value| {
        json!({
            "block_id":"block:B", "creator_name":CREATOR, "name":name, "payload":payload
        })
    };
    let blocked = event(
        "program_status_changed",
        json!({
            "id":"job", "record":{"state":"blocked","title":"Job"}, "status_revision":10
        }),
    );
    let queued = json!({"payload":{"type":"session_event","payload":{
        "session_id":"session:A","event":{"type":"block_event","payload":blocked}
    }}});
    let snapshot =
        json!({"status_revision":11,"records":[{"id":"job","state":"done","title":"Job"}]});
    activity.seed("block:B".into(), &snapshot, std::iter::once(&queued));
    assert!(activity.publish(&mut board, now));
    assert_eq!(board.reports["block:B"].state, Progress::Done);
    activity.observe(
        &board,
        "session:A",
        &queued["payload"]["payload"]["event"]["payload"],
        now,
    );
    activity.observe(
        &board,
        "session:A",
        &event(
            "program_status_removed",
            json!({"ids":["job"],"status_revision":11}),
        ),
        now,
    );
    assert!(!activity.publish(&mut board, now));
    activity.observe(
        &board,
        "session:A",
        &event(
            "program_status_changed",
            json!({"id":"job","record":{"state":"blocked","title":"Job"},"status_revision":12}),
        ),
        now,
    );
    assert!(activity.publish(&mut board, now));
    assert_eq!(board.reports["block:B"].state, Progress::Blocked);
    activity.observe(&board, "session:A", &event("child_exited", json!({})), now);
    assert!(activity.publish(&mut board, now));
    activity.sync(&board);
    activity.seed("block:B".into(), &snapshot, std::iter::empty());
    assert!(!activity.publish(&mut board, now));
    assert!(board.reports.is_empty());
    activity.observe(
        &board,
        "session:A",
        &event(
            "program_status_changed",
            json!({"id":"job","record":{"state":"working"},"status_revision":13}),
        ),
        now,
    );
    assert!(activity.publish(&mut board, now));
    assert_eq!(board.reports["block:B"].state, Progress::Working);

    let mut old = Activity::default();
    old.sync(&board);
    old.seed(
        "block:B".into(),
        &json!({"records":[{"id":"job","state":"done"}]}),
        std::iter::once(&queued),
    );
    old.publish(&mut board, now);
    assert!(board.reports.is_empty());
}

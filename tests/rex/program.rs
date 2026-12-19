use mpx::rex::program::Records;
use mpx::vt::{Report, VtScreen};
use serde_json::json;
use sha2::{Digest, Sha256};

#[test]
fn only_live_reports_are_observed_and_queries_do_not_reflect_untrusted_text() {
    let mut s = VtScreen::new(80, 24);
    s.feed(b"\x1b]7501;state=done\x07\x1b]7501;?\x07");
    assert!(s.take_reports().is_empty() && s.take_responses().is_empty());
    s.listen_reports();
    for byte in b"\x1b]7501;?\x1b\\\x1b]7501;state=working\x07\x1b]7577;hello\x1b\\\x1b]52;c;?\x07\x1b]52;c;YQ==\x07\x1b]133;A\x07\x1bc"{
        s.feed(&[*byte]);
    }
    assert_eq!(s.take_responses(), vec![b"\x1b]7501;?\x1b\\"]);
    assert_eq!(
        s.take_reports(),
        vec![
            Report::Status(b"state=working".to_vec()),
            Report::Resume(b"hello".to_vec()),
            Report::Clipboard(b"YQ==".to_vec()),
            Report::Prompt,
            Report::Reset
        ]
    );
    assert!(s.take_reports().is_empty());
}

fn update(r: &mut Records, body: &str) {
    r.apply(
        Report::Status(body.as_bytes().to_owned()),
        1000,
        Some((5, "build")),
    );
}

#[test]
fn program_hierarchy_inherits_app_replaces_values_and_expires_transient_work() {
    let mut r = Records::default();
    update(
        &mut r,
        "state = working:app=cargo:title=%%%%:progress=7:progress=32",
    );
    update(&mut r, "id=build:state=idle:app=rustc");
    update(
        &mut r,
        "id=build/a:state=blocked:kind=question:msg=QWJj:title=Qg",
    );
    update(&mut r, "id=builder:state=done:progress=100:kind=auth");
    let s = r.status();
    let rows = s["records"].as_array().unwrap();
    assert_eq!(rows[0]["progress"], 32);
    assert_eq!(
        rows[2],
        json!({"id":"build/a","effective_app":"rustc","title":"B","msg":"Abc","state":"blocked","kind":"question","updated_at":"1970-01-01T00:00:01Z","owner":{"pid":5,"name":"build"}})
    );
    assert_eq!(rows[3]["effective_app"], "cargo");
    assert!(rows[3].get("kind").is_none() && rows[3].get("progress").is_none());
    for bad in [
        "state=clear:msg=AAA=",
        "state=clear:title=A",
        "id=foo//bar:state=idle",
        "id=/bad:state=clear",
        "state=unknown",
        "state=error:msg=Cg==",
        "state=clear:title=8A",
    ] {
        update(&mut r, bad);
        assert_eq!(r.status(), s);
    }
    update(&mut r, "id=build:state=clear");
    assert_eq!(r.status()["records"][1]["id"], "builder");
    assert_eq!(r.apply(Report::Prompt, 2000, None).len(), 1);
    update(&mut r, "state=blocked");
    assert_eq!(r.exited().len(), 1);
    assert_eq!(r.status()["records"][0]["state"], "done");
    assert_eq!(r.apply(Report::Reset, 3000, None).len(), 1);
    assert_eq!(r.status()["records"], json!([]));
}

#[test]
fn status_revisions_order_snapshots_evictions_and_replacement_actors() {
    let mut records = Records::default();
    let initial = records.status()["status_revision"].as_u64().unwrap();
    for i in 0..64 {
        update(&mut records, &format!("id=job{i}:state=working"));
    }
    let before = records.status()["status_revision"].as_u64().unwrap();
    assert!(before > initial);
    let events = records.apply(Report::Status(b"id=extra:state=done".to_vec()), 1000, None);
    assert_eq!(events[0].0, "program_status_removed");
    assert_eq!(events[1].0, "program_status_changed");
    let removed = events[0].1["status_revision"].as_u64().unwrap();
    let changed = events[1].1["status_revision"].as_u64().unwrap();
    assert!(before < removed && removed < changed);
    assert_eq!(records.status()["status_revision"], changed);
    let replacement = Records::default();
    assert!(replacement.status()["status_revision"].as_u64().unwrap() > changed);
}

#[test]
fn copy_events_are_scoped_to_the_latest_write_expire_and_split_on_utf8() {
    let mut r = Records::default();
    assert!(
        r.apply(Report::Clipboard(b"bad!".to_vec()), 1, None)
            .is_empty()
    );
    let events = r.apply(Report::Clipboard(b"4piDeA==".to_vec()), 1, None);
    assert_eq!(
        events,
        vec![("clipboard_written", json!({"text":"☃x","id":1,"bytes":4}))]
    );
    assert_eq!(
        r.clipboard(1, None, 0, 1).unwrap(),
        json!({"id":1,"total":4,"data":"☃","eof":false})
    );
    assert_eq!(r.clipboard(1, Some(1), 3, 1).unwrap()["data"], "x");
    r.apply(Report::Clipboard(b"aGk".to_vec()), 100, None);
    assert_eq!(r.clipboard(100, Some(1), 0, 0), None);
    assert_eq!(r.clipboard(100, None, 99, 0).unwrap()["eof"], true);
    assert!(r.clipboard(60101, None, 0, 0).is_none());
}

#[test]
fn resume_requires_the_live_token_a_recent_owner_and_valid_arguments() {
    use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
    let key = "dummy-token-replace-me";
    let signed = |body: &str| {
        let digest = Sha256::digest(format!("{body}:{key}"));
        format!("{body}:mac={digest:x}")
    };
    let mut r = Records::default();
    let cwd = if cfg!(windows) { r"C:\tmp" } else { "/tmp" };
    let good = signed(&format!(
        "pid=10:time=100:argv=Y2F0,,YQ==:cwd={}",
        STANDARD_NO_PAD.encode(cwd)
    ));
    let receive =
        |r: &mut Records, msg: &str| r.resume(msg.as_bytes(), key, 100_000, (10, "cat"), None);
    let (kind, changed) = receive(&mut r, &good).unwrap();
    assert_eq!(kind, "program_resume_changed");
    assert_eq!(changed["reason"], "report");
    assert_eq!(changed["records"][0]["program"], "cat");
    assert!(changed["records"][0].get("command").is_none());
    let saved = r.resume_records();
    assert_eq!(saved["records"][0]["command"], json!(["cat", "", "a"]));
    assert_eq!(
        r.check_owners(Some(2), |_| Some("first".into())),
        (true, None)
    );
    assert_eq!(
        r.check_owners(Some(2), |_| Some("first".into())),
        (true, None)
    );
    assert_eq!(saved["records"][0]["untrusted_reason"], "no_rule");
    assert_eq!(saved["records"][0]["cwd"], cwd);
    assert!(
        r.resume(
            good.as_bytes(),
            "different-token-replace-me",
            100_000,
            (10, "cat"),
            None
        )
        .is_none()
    );
    for bad in [
        "pid=10:time=101:clear=1:pid=10",
        "pid=20:time=101:clear=1",
        "pid=10:time=101:clear=1:need=x",
        "pid=10:time=99:clear=1",
        "pid=10:time=200:clear=1",
        "pid=10:time=101:argv=Li9jYXQ=",
        "pid=10:time=101:argv=LWE=",
        "pid=10:time=101:argv=Y2F0,Cg==",
        "pid=10:time=101:argv=Y2F0:cwd=Lg==",
        "pid=10:time=101:argv=Y2F0:clear=1",
        "pid=10:time=101:argv=",
    ] {
        assert!(receive(&mut r, &signed(bad)).is_none(), "{bad}");
        assert_eq!(r.resume_records(), saved);
    }
    assert_eq!(
        receive(&mut r, &signed("pid=10:time=101:clear=1"))
            .unwrap()
            .1,
        json!({"records":[],"reason":"clear"})
    );
    assert!(receive(&mut r, &good).is_none());
    assert_eq!(r.resume_records(), json!({"records":[]}));
    receive(&mut r, &signed("pid=10:time=102:argv=Y2F0")).unwrap();
    assert!(r.check_owners(Some(2), |_| Some("first".into())).0);
    let (watch, change) = r.check_owners(Some(2), |_| Some("reused".into()));
    assert!(!watch);
    assert_eq!(
        change.unwrap().1,
        json!({"records":[],"reason":"owner_exited"})
    );
    assert!(r.check_owners(Some(2), |_| None).1.is_none());
}

#[test]
fn terminal_reports_follow_their_process_and_emit_structured_progress_and_notifications() {
    let mut s = VtScreen::new(24, 5);
    s.listen_reports();
    s.feed(b"\x1b]2;widget;test\x07\x1b]7;file://localhost/opt\x1b\\\x07");
    s.feed(b"\x1b]777;notify;Build;Fail;error\x07\x1b]9;done\x07\x1b]9;4;1;151\x07");
    s.feed(b"\x1b]9;4;2;42\x07\x1b]9;4;3;22\x07\x1b]9;4;4\x07\x1b]9;4;0\x07");
    let mut r = Records::default();
    let changes = s
        .take_reports()
        .into_iter()
        .flat_map(|event| r.apply(event, 1234, Some((42, "runner"))))
        .collect::<Vec<_>>();
    assert_eq!(
        r.title(),
        json!({"title":"widget;test","owner":{"pid":42,"name":"runner"}})
    );
    assert_eq!(
        r.pwd(),
        json!({"pwd":"file://localhost/opt","owner":{"pid":42,"name":"runner"}})
    );
    assert_eq!(
        changes,
        vec![
            ("title_changed", r.title()),
            ("pwd_changed", r.pwd()),
            ("bell", json!({})),
            (
                "desktop_notification",
                json!({"title":"Build","body":"Fail;error"})
            ),
            ("desktop_notification", json!({"title":"","body":"done"})),
            ("progress_report", json!({"state":"set","progress":100})),
            ("progress_report", json!({"state":"error","progress":42})),
            ("progress_report", json!({"state":"indeterminate"})),
            ("progress_report", json!({"state":"pause"})),
            ("progress_report", json!({"state":"remove"})),
        ]
    );
    assert!(
        r.apply(
            Report::Notification {
                title: "danger".into(),
                body: "hello\u{1b}".into()
            },
            0,
            None
        )
        .is_empty()
    );
    r.apply(Report::Reset, 1500, None);
    assert_eq!(r.title(), json!({"title":""}));
    assert_eq!(r.pwd(), json!({}));
}

#[test]
fn status_events_distinguish_prompt_clear_exit_and_reset() {
    for (report, reason) in [
        (Some(Report::Prompt), "prompt"),
        (Some(Report::Status(b"state=clear".to_vec())), "clear"),
        (Some(Report::Reset), "reset"),
        (None, "child_exited"),
    ] {
        let mut r = Records::default();
        let changed = r.apply(Report::Status(b"state=working".to_vec()), 1000, None);
        assert_eq!(
            changed,
            vec![(
                "program_status_changed",
                json!({"reason":"report","id":"","record":r.status()["records"][0],"status_revision":r.status()["status_revision"]})
            )]
        );
        let removed = if let Some(rep) = report {
            r.apply(rep, 2000, None)
        } else {
            r.exited()
        };
        assert_eq!(
            removed,
            vec![(
                "program_status_removed",
                json!({"reason":reason,"ids":[""],"status_revision":r.status()["status_revision"]})
            )]
        );
        assert!(r.exited().is_empty());
    }
}

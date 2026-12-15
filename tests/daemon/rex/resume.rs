use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

async fn start(c: &mut Control, root: &Path, command: Value) -> (String, String) {
    let options = json!({"shell":"none","command":command,"cwd":root,
        "env":{"TOKEN_FILE":root.join("token"),"PATH":"/bin:/usr/bin","HOME":root}});
    let made = c
        .call(
            "session.create",
            json!({"initial_windows":[{"layout":{"block":{
                "flavor":SHELL,"options":options
            }}}]}),
        )
        .await
        .unwrap();
    let sid = made["session_id"].as_str().unwrap().to_owned();
    let bid = made["initial_windows"][0]["block_ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    c.call("session.attach", json!({"session_id":sid}))
        .await
        .unwrap();
    (sid, bid)
}

async fn report_cat(c: &mut Control, sid: &str, bid: &str, root: &Path, file: &Path) -> Value {
    let pid = loop {
        let value = term(c, sid, bid, "process", json!({})).await;
        if value["foreground"]["name"] == "cat" {
            break value["foreground"]["pid"].as_u64().unwrap();
        }
        tokio::task::yield_now().await;
    };
    let key = std::fs::read_to_string(root.join("token")).unwrap();
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let body = format!(
        "pid={pid}:time={time}:argv={},{}",
        STANDARD.encode("/bin/cat"),
        STANDARD.encode(file.to_str().unwrap())
    );
    let mac = Sha256::digest(format!("{body}:{key}"));
    let data = format!("\x1b]7577;{body}:mac={mac:x}\x07\n");
    term(c, sid, bid, "write", json!({"data":data})).await;
    loop {
        let v = term(c, sid, bid, "program_resume_records", json!({})).await;
        if let Some(record) = v["records"].as_array().and_then(|a| a.first()) {
            return record.clone();
        }
        tokio::task::yield_now().await;
    }
}

async fn restored(root: &Path, sid: &str, bid: &str) -> String {
    let server = Server::start(root, true).await;
    let mut c = server.control().await;
    c.call("session.attach", json!({"session_id":sid}))
        .await
        .unwrap();
    term(
        &mut c,
        sid,
        bid,
        "write",
        json!({"data":"echo ready-$((6*7))\n"}),
    )
    .await;
    let content = loop {
        let value = term(&mut c, sid, bid, "format", json!({"trim":true})).await;
        let text = value["content"].as_str().unwrap();
        if text.contains("ready-42") {
            break text.to_owned();
        }
        tokio::task::yield_now().await;
    };
    c.close().await;
    server.finish().await;
    content
}

#[tokio::test]
async fn authenticated_report_resumes_a_verified_foreground_program_and_returns_to_a_shell() {
    timeout(LIMIT, async {
        let dir = temp();
        let root = dir.path();
        let file = root.join("a file $(false)");
        std::fs::write(&file, "resumed command\n").unwrap();
        let rule = format!(
            r#"rex.set("resume.trust.read",{{command={{"/bin/cat","{}"}}}})"#,
            file.display()
        );
        std::fs::write(root.join("init.lua"), rule).unwrap();
        let server = Server::start(root, true).await;
        let mut c = server.control().await;
        let (sid, bid) = start(
            &mut c,
            root,
            json!([
                "/bin/sh",
                "-c",
                r#"printf %s "$OSC7577_TOKEN" > "$TOKEN_FILE"; exec /bin/cat"#
            ]),
        )
        .await;
        let report = report_cat(&mut c, &sid, &bid, root, &file).await;
        // SAFETY: geteuid only reads the current effective user ID.
        let root_user = unsafe { libc::geteuid() } == 0;
        assert_eq!(report["trusted"] == true, !root_user, "{report}");
        if !root_user {
            assert_eq!(report["rule"], "read");
        }
        loop {
            let frame = c.next_event().await.unwrap();
            let e = &frame["payload"]["payload"]["event"]["payload"];
            if e["block_id"] == bid && e["name"] == "program_resume_changed" {
                let event = &e["payload"]["records"][0];
                assert_eq!(event["trusted"], report["trusted"]);
                assert_eq!(event["rule"], report["rule"]);
                assert_eq!(event["untrusted_reason"], report["untrusted_reason"]);
                assert!(event.get("command").is_none());
                assert!(!event.to_string().contains("$(false)"));
                break;
            }
        }
        c.close().await;
        server.finish().await;
        let result = restored(root, &sid, &bid).await;
        assert_eq!(result.contains("resumed command"), !root_user, "{result}");
    })
    .await
    .unwrap()
}

enum Change {
    None,
    Executable,
    Rule,
}

async fn detect(change: Change) {
    use std::os::unix::fs::symlink;
    let dir = temp();
    let root = dir.path();
    let file = root.join("output");
    // Some coreutils builds validate the basename of argv[0].
    let reader = root.join("cat");
    std::fs::write(&file, "eligible\n").unwrap();
    let config = root.join("init.lua");
    let rule = format!(
        r#"rex.set("resume.trust.test",{{command={{"cat"}},detect=true,run={{"{}","{}"}}}})"#,
        reader.display(),
        file.display()
    );
    symlink("/bin/cat", &reader).unwrap();
    let server = Server::start(root, true).await;
    let mut c = server.control().await;
    let (sid, bid) = start(&mut c, root, json!(["/bin/cat"])).await;
    std::fs::write(&config, &rule).unwrap();
    let loaded = c.call("server.config_reload", json!({})).await.unwrap();
    assert_eq!(loaded["diagnostics"], json!([]));
    let record = term(&mut c, &sid, &bid, "program_resume_records", json!({})).await;
    if unsafe { libc::geteuid() } != 0 {
        let r = &record["records"][0];
        assert_eq!(r["trusted"], true, "{r}");
        assert_eq!(r["source"], "detected");
        assert_eq!(r["command"], json!([reader, file]));
    }
    c.close().await;
    server.finish().await;
    let folder = root
        .join("state/rex/sessions")
        .join(mpx::store::component(&sid));
    let snapshot = mpx::store::SnapshotStore::in_dir(&folder)
        .load()
        .unwrap()
        .unwrap();
    // SAFETY: geteuid only reads the current effective user ID.
    let root_user = unsafe { libc::geteuid() } == 0;
    assert_eq!(snapshot.windows[0].panes[0].program.is_some(), !root_user);
    match change {
        Change::None => (),
        Change::Executable => {
            use std::os::unix::fs::PermissionsExt;
            let replacement = root.join("replacement");
            std::fs::write(&replacement, "#!/bin/sh\nprintf '%s\\n' \"$1\"\n").unwrap();
            std::fs::set_permissions(&replacement, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::remove_file(&reader).unwrap();
            symlink(replacement, &reader).unwrap();
        }
        Change::Rule => std::fs::write(config, "rex.set('resume.defaults',false)").unwrap(),
    }
    let text = restored(root, &sid, &bid).await;
    assert!(!text.contains(file.to_str().unwrap()), "{text}");
    assert_eq!(
        text.contains("eligible"),
        !root_user && matches!(change, Change::None),
        "{text}"
    );
}

#[tokio::test]
async fn detection_enabled_on_reload_runs_the_fixed_command_once() {
    timeout(LIMIT, detect(Change::None)).await.unwrap();
}
#[tokio::test]
async fn a_retargeted_executable_is_never_launched_even_when_the_rule_is_unchanged() {
    timeout(LIMIT, detect(Change::Executable)).await.unwrap();
}
#[tokio::test]
async fn removing_the_rule_reopens_the_shell_instead_of_the_saved_program() {
    timeout(LIMIT, detect(Change::Rule)).await.unwrap();
}

#[tokio::test]
async fn bad_init_reports_a_line_number_without_applying_partial_rules_and_can_be_reloaded() {
    timeout(LIMIT, async {
        let dir = temp();
        let path = dir.path().join("init.lua");
        let first =
            "rex.set('resume.trust.read',{command={'cat'},detect=true})\nerror('broken config')";
        std::fs::write(&path, first).unwrap();
        let initial = rex::script::Scripts::initial(Some(&path)).report();
        assert_eq!(initial["settings_incomplete"], true);
        assert_eq!(initial["resume_rules"], json!([]));
        let server = Server::start(dir.path(), true).await;
        let mut c = server.control().await;
        let map = c.call("client.keymap", json!({})).await.unwrap();
        assert_eq!(map["config"]["generation"], 1);
        assert_eq!(map["config"]["hash"].as_str().unwrap().len(), 64);
        assert_eq!(
            map["diagnostics"],
            json!([{"severity":"error","source":"init.lua:2","message":"broken config"}])
        );
        std::fs::write(path, "rex.bind('ctrl+b>m', 'pane.zoom')").unwrap();
        let reload = c.call("server.config_reload", json!({})).await.unwrap();
        assert_eq!(reload["generation"], 2);
        assert_eq!(reload["diagnostics"], json!([]));
        assert_eq!(
            c.call("client.keymap", json!({})).await.unwrap()["diagnostics"],
            json!([])
        );
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn foreground_exit_clears_the_report_and_the_previously_saved_program() {
    timeout(LIMIT, async {
        let dir = temp();
        let root = dir.path();
        let file = root.join("out");
        std::fs::write(
            root.join("init.lua"),
            format!(
                r#"rex.set("resume.trust.test",{{command={{"cat","{}"}}}})"#,
                file.display()
            ),
        )
        .unwrap();
        let server = Server::start(root, true).await;
        let mut c = server.control().await;
        let (sid, bid) = start(
            &mut c,
            root,
            json!([
                "/bin/sh",
                "-ic",
                r#"printf %s "$OSC7577_TOKEN" > "$TOKEN_FILE"; /bin/cat; read x"#
            ]),
        )
        .await;
        let reported = report_cat(&mut c, &sid, &bid, root, &file).await;
        let process = term(&mut c, &sid, &bid, "process", json!({})).await;
        assert_eq!(process["ancestors"][0], process["child"]);
        assert_eq!(process["foreground"]["pid"], reported["owner"]["pid"]);
        assert_ne!(process["child"]["pid"], reported["owner"]["pid"]);
        assert!(
            process["foreground"]["invoked_path"]
                .as_str()
                .unwrap()
                .ends_with("/cat")
        );
        assert!(!process.to_string().contains("OSC7577_TOKEN"));
        let folder = root
            .join("state/rex/sessions")
            .join(mpx::store::component(&sid));
        let store = mpx::store::SnapshotStore::in_dir(&folder);
        let saved = || {
            store
                .load()
                .ok()
                .flatten()
                .is_some_and(|s| s.windows[0].panes[0].program.is_some())
        };
        // SAFETY: geteuid reads only the current effective ID.
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(reported["trusted"], true, "{reported}");
            while !saved() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        term(&mut c, &sid, &bid, "write", json!({"data":"\u{4}"})).await;
        loop {
            let frame = c.next_event().await.unwrap();
            let event = &frame["payload"]["payload"]["event"]["payload"];
            if event["block_id"] == bid
                && event["name"] == "program_resume_changed"
                && event["payload"]["reason"] == "owner_exited"
            {
                assert_eq!(event["payload"]["records"], json!([]));
                break;
            }
        }
        let records = term(&mut c, &sid, &bid, "program_resume_records", json!({})).await;
        assert_eq!(records, json!({"records":[]}));
        while saved() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

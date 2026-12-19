//! Verify what a raw foreground program gets through the public protocol.
use super::{
    Command, Control, Duration, LIMIT, Server, Value, cat, create, json, temp, term, timeout,
};

/// Request the test's terminal modes and report a fixed-length sample
/// through the title. Hex keeps arbitrary PTY bytes out of text encoding.
async fn recorder(
    c: &mut Control,
    sid: &str,
    enable: &str,
    size: Value,
    expected: &[u8],
) -> String {
    let script = format!(
        r#"/bin/stty raw -echo
printf '{enable}\033]2;ready\007'
data=$(/usr/bin/od -A n -t x1 -v -N {} | tr -d ' \n')
printf '\033]2;bytes%s\007' "$data"
exec /bin/cat"#,
        expected.len()
    );
    let mut layout = cat();
    layout["block"]["options"]["command"] = json!(["/bin/sh", "-c", script]);
    layout["block"]["options"]["size"] = size;
    let win = c
        .call(
            "session.new_window",
            json!({"session_id":sid,"layout":layout}),
        )
        .await
        .unwrap();
    let block = win["block_ids"][0].as_str().unwrap();
    loop {
        if term(c, sid, block, "title", json!({})).await["title"] == "ready" {
            return block.into();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn check_input(c: &mut Control, sid: &str, block: &str, expected: &[u8]) {
    loop {
        let title = term(c, sid, block, "title", json!({})).await;
        if let Some(hex) = title["title"]
            .as_str()
            .and_then(|s| s.strip_prefix("bytes"))
        {
            let actual = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn attached(server: &Server) -> (Control, String) {
    let mut c = server.control().await;
    let (sid, _, _) = create(&mut c).await;
    c.call("session.attach", json!({"session_id":sid}))
        .await
        .unwrap();
    (c, sid)
}

#[tokio::test]
async fn legacy_mouse_and_wheel_keep_high_coordinate_octets_through_the_pty() {
    use mpx::keys::{MouseButton::Left, MouseEvent, MouseEventKind::*, MouseTracking, TermModes};
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut c, sid) = attached(&server).await;
        let expected = b"\x1b[M \x9c\x26\x1b[M\x60\x9c\x26";
        let size = json!({"columns":160,"rows":24});
        let block = recorder(&mut c, &sid, r"\033[?1000h", size, expected).await;
        let modes = TermModes {
            mouse_tracking: MouseTracking::X10,
            ..Default::default()
        };
        for kind in [Down(Left), ScrollUp] {
            let e = MouseEvent {
                kind,
                column: 123,
                row: 5,
                modifiers: Default::default(),
            };
            let Some(Command::Request {
                method,
                session,
                mut payload,
            }) = Command::pointer(&sid, &block, &modes, e)
            else {
                panic!("missing event")
            };
            payload["session_id"] = json!(session);
            c.call(method, payload).await.unwrap();
        }
        check_input(&mut c, &sid, &block, expected).await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn mobile_key_events_follow_kitty_mode_inside_the_target_pty() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut c, sid) = attached(&server).await;
        let expected = b"\x1b[101;;233u\x1b[101;1:3u";
        let block = recorder(&mut c, &sid, r"\033[>31u", Value::Null, expected).await;
        for composing in [true, false] {
            let key = json!({
                "key":"key_e","text":"é","mods":"alt","consumed_mods":"alt",
                "unshifted_codepoint":101,"composing":composing,"action":"press"
            });
            let reply = c
                .call(
                    "client.key",
                    json!({"session_id":sid,"block_id":block,"key":key}),
                )
                .await
                .unwrap();
            assert_eq!(reply, json!({"handled":false}));
        }
        let release = json!({
            "key":"key_e","text":"","mods":"","consumed_mods":"",
            "unshifted_codepoint":101,"composing":false,"action":"release"
        });
        let event = json!({"type":"key","payload":release});
        let reply = c
            .call(
                "block.event",
                json!({"session_id":sid,"block_id":block,"event":event}),
            )
            .await
            .unwrap();
        assert_eq!(reply, json!({}));
        check_input(&mut c, &sid, &block, expected).await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn cell_metrics_reach_the_foreground_application_after_rotation_and_handoff() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut phone, sid) = attached(&server).await;
        let mut desktop = server.control().await;
        desktop
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        // The non-owner's resize stays pending until handoff. Only the
        // applied dimensions may be reported to the program.
        let expected = concat!(
            "\x1b[48;60;39;1140;390t",
            "\x1b[48;20;83;380;830t",
            "\x1b[48;20;83;400;913t",
            "\x1b[48;36;100;576;800t",
        )
        .as_bytes();
        let size = json!({"columns":39,"rows":60,"cell_width_px":10,"cell_height_px":19});
        let block = recorder(&mut phone, &sid, r"\033[?2048h", size, expected).await;
        for c in [&mut phone, &mut desktop] {
            let request = json!({"session_id":sid,"block_ids":[block],"mode":"request"});
            c.call("session.own_block", request).await.unwrap();
        }
        let wide = json!({"columns":100,"rows":36,"cell_width_px":8,"cell_height_px":16});
        let landscape = json!({"columns":83,"rows":20});
        let larger = json!({"columns":83,"rows":20,"cell_width_px":11,"cell_height_px":20});
        term(&mut desktop, &sid, &block, "resize", wide).await;
        term(&mut phone, &sid, &block, "resize", landscape).await;
        term(&mut phone, &sid, &block, "resize", larger).await;
        phone
            .call(
                "session.disown_block",
                json!({"session_id":sid,"block_ids":[block]}),
            )
            .await
            .unwrap();
        check_input(&mut desktop, &sid, &block, expected).await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn focus_mouse_and_paste_are_ordered_and_respect_the_selected_modes() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut c, sid) = attached(&server).await;
        let expected = concat!(
            "\x1b[O\x1b[I",
            "\x1b[<0;39;86M\x1b[<32;50;86M\x1b[<0;-6;48m",
            "\x1b[<67;39;86M",
            "\x1b[200~λ\n [201~end\x1b[201~",
        )
        .as_bytes();
        let size = json!({"columns":83,"rows":20,"cell_width_px":11,"cell_height_px":19});
        let modes = r"\033[?1004h\033[?1002h\033[?1016h\033[?2004h";
        let block = recorder(&mut c, &sid, modes, size, expected).await;
        for (kind, payload) in [
            ("focus", json!({"action":"in"})),
            ("focus", json!({"action":"out"})),
            ("focus", json!({"action":"out"})),
            ("focus", json!({"action":"in"})),
            (
                "mouse",
                json!({"button":"left","action":"press","x":3,"y":4}),
            ),
            (
                "mouse",
                json!({"button":"left","action":"motion","x":3,"y":4}),
            ),
            (
                "mouse",
                json!({"button":"left","action":"motion","x":4,"y":4}),
            ),
            (
                "mouse",
                json!({"button":"left","action":"release","x":-1,"y":2}),
            ),
            ("wheel", json!({"delta_x":1,"x":3,"y":4})),
            ("paste", json!({"text":"λ\n\x1b[201~end"})),
        ] {
            let event = json!({"type":kind,"payload":payload});
            c.call(
                "block.event",
                json!({"session_id":sid,"block_id":block,"event":event}),
            )
            .await
            .unwrap();
        }
        check_input(&mut c, &sid, &block, expected).await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn shared_tui_drains_two_panes_and_keeps_the_last_line_after_a_burst() {
    use mpx::rex::{hosts::Profiles, tui::Console, workspace::Launch};
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut client = server.control().await;
        let (sid, _, input) = create(&mut client).await;
        client.call("session.attach", json!({"session_id":sid})).await.unwrap();
        let mut log = cat();
        log["block"]["options"]["command"] = json!([
            "/bin/sh", "-c",
            "stty -echo; echo ready; read start; i=0; while [ $i -lt 2500 ]; do printf 'entry %s\\n' \"$i\"; i=$((i+1)); done; echo log-done; exec /bin/cat"
        ]);
        let split = client.call("session.new_split",json!({
            "session_id":sid,"focus":false,"anchor_id":input,
            "direction":"horizontal","side":"after","layout":log
        })).await.unwrap();
        let log = split["block_ids"][0].as_str().unwrap();
        let mut console = Console::launch(
            &Default::default(), Profiles::default(),
            Launch {host:"Local".into(),local:server.endpoint.clone(),session:Some(sid.clone()),autostart:false},
            dir.path().join("peers"), (98,24)
        ).unwrap();
        let shows = |console:&Console,id:&str,text:&str| {
            console.app.screen(id).is_some_and(|(s,_)| s.snapshot().contains(text))
        };
        while !shows(&console,log,"ready") {
            console.next().await.unwrap();
        }
        term(&mut client,&sid,log,"write",json!({"data":"start\r"})).await;
        console.input(mpx::keys::Event::Paste("interactive".into())).unwrap();
        while !shows(&console,log,"log-done") || !shows(&console,&input,"interactive") {
            console.next().await.unwrap();
        }
        assert!(shows(&console,log,"entry 2499"));
        assert!(!shows(&console,log,"interactive"));
        let mut display = mpx::vt::VtScreen::live(98,24);
        display.feed(&console.app.frame().unwrap());
        assert!(display.snapshot().contains("interactive"));
        assert!(display.snapshot().contains("log-done"));
        drop(console);
        client.close().await;
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn workspace_loads_an_inactive_tabs_status_on_attach_and_follows_live_changes() {
    use mpx::rex::workspace::{Connect, Progress, Update};

    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut c, sid) = attached(&server).await;
        let mut layout = cat();
        layout["block"]["options"]["command"] = json!([
            "/bin/sh",
            "-c",
            r#"printf '\033]7501;state=idle:app=codex\007'
read line
printf '\033]7501;state=working:app=codex\007'
read line
printf '\033]7501;state=idle\007'
exec /bin/cat"#
        ]);
        let window = c
            .call(
                "session.new_window",
                json!({"session_id":sid,"focus":false,"layout":layout}),
            )
            .await
            .unwrap();
        let block = window["block_ids"][0].as_str().unwrap();
        timeout(Duration::from_millis(400), async {
            loop {
                let reply = term(&mut c, &sid, block, "program_status", json!({})).await;
                if reply["records"][0]["app"] == "codex" {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("terminal never emitted its initial status");
        let (client, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            preferred: Some(sid.clone()),
            pin: None,
            autostart: false,
        }
        .start();
        for (state, text) in [
            (Some(Progress::Idle), "codex · Idle"),
            (Some(Progress::Working), "codex · Working"),
            (None, ""),
        ] {
            timeout(Duration::from_millis(350), async {
                loop {
                    let update = updates.recv().await.unwrap();
                    let Update::State(board) = update else {
                        panic!("unexpected workspace update: {update:?}");
                    };
                    assert!(!board.panes.iter().any(|p| p.item.id == block));
                    let report = board.reports.get(block);
                    if report.map(|r| r.state) == state {
                        assert_eq!(report.map_or("", |r| &r.text), text);
                        break;
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("workspace never showed {state:?}"));
            if state.is_some() {
                term(&mut c, &sid, block, "write", json!({"data":"next\n"})).await;
            }
        }
        drop(client);
        drop(updates);
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn clients_recover_their_own_theme_and_only_notify_a_subscribed_program_on_change() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut desktop, sid) = attached(&server).await;
        let mut phone = server.control().await;
        phone
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let expected = b"\x1b]11;rgb:0101/2323/4545\x07\x1b[?997;1n\x1b[?997;2n\x1b[?997;1n!";
        let script = format!(
            r#"/bin/stty raw -echo
printf '\033]11;?\007\033[?996n\033[?2031h\033]2;ready\007'
data=$(/usr/bin/od -A n -t x1 -v -N {} | tr -d ' \n')
printf '\033]2;bytes%s\007' "$data"
exec /bin/cat"#,
            expected.len()
        );
        let mut layout = cat();
        layout["block"]["options"]["theme"] = json!({"background":"012345"});
        layout["block"]["options"]["command"] = json!(["/bin/sh", "-c", script]);
        let window = desktop
            .call(
                "session.new_window",
                json!({"session_id":sid,"layout":layout}),
            )
            .await
            .unwrap();
        let block = window["block_ids"][0].as_str().unwrap();
        while term(&mut desktop, &sid, block, "title", json!({})).await["title"] != "ready" {
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        let take = json!({"session_id":sid,"block_ids":[block],"mode":"take"});
        desktop
            .call("session.own_block", take.clone())
            .await
            .unwrap();
        term(
            &mut desktop,
            &sid,
            block,
            "set_theme",
            json!({"background":"#ffeecc","scheme":"dark","palette":["5=cc9922"]}),
        )
        .await;
        term(
            &mut phone,
            &sid,
            block,
            "set_theme",
            json!({"background":"#ffeecc","palette":["5=#aabbcc"]}),
        )
        .await;
        let request = json!({"format":"vt","trim":true,"extra_palette":true});
        let palette = term(&mut desktop, &sid, block, "format", request.clone()).await;
        assert!(
            palette["content"]
                .as_str()
                .unwrap()
                .contains("4;5;rgb:cc/99/22")
        );
        let size = term(&mut desktop, &sid, block, "size", json!({})).await;
        assert_eq!(size["desired"], json!([]));
        phone.call("session.own_block", take).await.unwrap();
        let palette = term(&mut desktop, &sid, block, "format", request.clone()).await;
        assert!(
            palette["content"]
                .as_str()
                .unwrap()
                .contains("4;5;rgb:aa/bb/cc")
        );
        phone
            .call(
                "session.disown_block",
                json!({"session_id":sid,"block_ids":[block]}),
            )
            .await
            .unwrap();
        let palette = term(&mut desktop, &sid, block, "format", request).await;
        assert!(
            palette["content"]
                .as_str()
                .unwrap()
                .contains("4;5;rgb:cc/99/22")
        );
        term(&mut desktop, &sid, block, "write", json!({"data":"!"})).await;
        check_input(&mut desktop, &sid, block, expected).await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn each_explicit_request_reaches_the_terminal_in_order_and_handoffs_skip_unchanged_preferences()
 {
    use super::{Data, bytes_until};

    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut desktop = server.control().await;
        let mut phone = server.control().await;
        let (sid, _, bid) = create(&mut desktop).await;
        for client in [&mut desktop, &mut phone] {
            client
                .call("session.attach", json!({"session_id":sid}))
                .await
                .unwrap();
        }
        let desk = desktop.welcome["client"]["id"].clone();
        let mobile = phone.welcome["client"]["id"].clone();
        let t = phone.ticket(&sid, &bid, "terminal").await.unwrap();
        let mut data = Data::connect(&server.endpoint, &t, LIMIT).await.unwrap();
        bytes_until(&mut data, b"\"type\":\"resize\"").await;

        let take = json!({"session_id":sid,"block_ids":[bid],"mode":"take"});
        let layout = |w| json!({"columns":83, "rows":20,"cell_width_px":w,"cell_height_px":16});
        for _ in 0..2 {
            term(&mut desktop, &sid, &bid, "resize", layout(11)).await;
            term(
                &mut desktop,
                &sid,
                &bid,
                "set_theme",
                json!({"scheme":"dark"}),
            )
            .await;
        }
        desktop
            .call("session.own_block", take.clone())
            .await
            .unwrap();
        term(&mut phone, &sid, &bid, "resize", layout(10)).await;
        term(
            &mut phone,
            &sid,
            &bid,
            "set_theme",
            json!({"scheme":"dark"}),
        )
        .await;
        let before = term(&mut phone, &sid, &bid, "size", json!({})).await;
        assert_eq!(before["cell_width_px"], 11);
        let requests = before["desired"].as_array().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["client_id"], mobile);
        assert_eq!(requests[1]["client_id"], desk);
        for request in requests {
            time::OffsetDateTime::parse(
                request["updated_at"].as_str().unwrap(),
                &time::format_description::well_known::Rfc3339,
            )
            .unwrap();
        }
        // A cell-only handoff changes the PTY. The common theme does not
        // produce a second update just because ownership changed.
        phone.call("session.own_block", take.clone()).await.unwrap();
        term(
            &mut phone,
            &sid,
            &bid,
            "set_theme",
            json!({"scheme":"light"}),
        )
        .await;
        desktop.call("session.own_block", take).await.unwrap();
        let after = term(&mut phone, &sid, &bid, "size", json!({})).await;
        assert_eq!(after["desired"], before["desired"]);
        term(
            &mut desktop,
            &sid,
            &bid,
            "write",
            json!({"data":"after-handoff"}),
        )
        .await;
        let wire = String::from_utf8(bytes_until(&mut data, b"after-handoff").await).unwrap();
        let prefix = format!("\x1b_rex1;{};", data.nonce);
        let changes: Vec<Value> = wire
            .split(&prefix)
            .skip(1)
            .map(|part| serde_json::from_str(part.split_once("\x1b\\").unwrap().0).unwrap())
            .collect();
        let resize = |w, owner: Value| {
            json!({"type":"resize","cols":83,"rows":20,
            "cell_width_px":w,"cell_height_px":16,"owner":owner})
        };
        let dark = json!({"type":"theme","scheme":"dark"});
        assert_eq!(
            changes,
            [
                resize(11, Value::Null),
                dark.clone(),
                resize(11, Value::Null),
                dark.clone(),
                resize(10, mobile),
                json!({"type":"theme","scheme":"light"}),
                resize(11, desk.clone()),
                dark
            ]
        );

        // A final explicit request also acts as a control stream barrier.
        term(&mut desktop, &sid, &bid, "resize", layout(12)).await;
        let mut sizes = vec![];
        loop {
            let msg = phone.next_event().await.unwrap();
            let event = &msg["payload"]["payload"]["event"]["payload"];
            assert_ne!(event["name"], "theme_changed");
            if event["name"] == "size_changed" {
                let p = &event["payload"];
                let w = p["cell_width_px"].as_u64().unwrap();
                sizes.push((w, p.get("principal").is_some()));
                if w == 12 {
                    break;
                }
            }
        }
        assert_eq!(
            sizes,
            [(11, true), (11, true), (10, false), (11, false), (12, true)]
        );
        data.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

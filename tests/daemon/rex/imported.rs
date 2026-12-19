use super::*;

#[tokio::test]
async fn imported_pty_streams_through_the_socket_and_outlives_the_control_server() {
    use crate::daemon::support::{connect, logs_until, pty, serve_session};

    timeout(LIMIT, async {
        let dir = temp();
        let endpoint = serve_session(
            &dir.path().join("s"),
            "existing",
            &dir.path().join("independent"),
            Config::default(),
        ).await;
        let mut native = connect(&endpoint).await;
        native.spawn(pty("shell","/bin/cat",&[])).await.unwrap();
        let server = Server::start(dir.path(),false).await;
        let mut c = server.control().await;
        let reply = c.call("session.bootstrap", json!({
            "event_scope":"all",
            "data_tickets":[{"creator_name":CREATOR,"data_ref_id":"terminal","subprotocol":TERMINAL}]
        })).await.unwrap();
        let selected = &reply["attach_all"]["sessions"][0];
        assert_eq!(selected["label"], "existing");
        let sid = selected["session_id"].as_str().unwrap();
        let t = &reply["data_tickets"][0];
        let bid = t["block_id"].as_str().unwrap();
        let mut stream = Data::connect(&server.endpoint, t["ticket"].as_str().unwrap(), LIMIT).await.unwrap();
        assert!(bytes_until(&mut stream,b"\"type\":\"resize\"").await.starts_with(b"GHOSTSNP"));
        native.resize_pane("shell",75,19).await.unwrap();
        let resized=bytes_until(&mut stream,b"\"cols\":75").await;
        assert!(String::from_utf8_lossy(&resized).contains("\"rows\":19"));
        term(&mut c,sid,bid,"set_theme",json!({"background":"123456"})).await;
        bytes_until(&mut stream,b"\"background\":\"123456\"").await;
        term(&mut c,sid,bid,"write",json!({"data":"from-remote\r"})).await;
        bytes_until(&mut stream,b"from-remote").await;
        stream.close().await;
        c.close().await;
        server.finish().await;
        let mut retained = connect(&endpoint).await;
        retained.send_input("shell","still-running\r").await.unwrap();
        let logs = logs_until(&mut native,"shell","still-running").await;
        assert!(logs.contains("from-remote"));
        native.shutdown().await.unwrap();
    }).await.unwrap()
}

#[tokio::test]
async fn a_respawn_with_the_same_pane_id_replaces_the_screen_and_restarts_process_events() {
    use crate::daemon::support::{connect, exit_code, pty, serve_session};

    timeout(LIMIT, async {
        let dir = temp();
        let endpoint = serve_session(
            &dir.path().join("s"),
            "restarted",
            &dir.path().join("existing"),
            Config::default(),
        )
        .await;
        let mut native = connect(&endpoint).await;
        let mut opts = pty("shell", "/bin/sh", &["-c", "printf first-process; exit 3"]);
        opts.remain_on_exit = Some(true);
        native.spawn(opts).await.unwrap();
        assert_eq!(exit_code(&mut native, "shell").await, Some(3));
        let before = native.terminal_position("shell").await.unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (tx, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            preferred: None,
            pin: None,
            autostart: false,
        }
        .start();
        let Some(Update::State(board)) = updates.recv().await else {
            panic!("missing imported session");
        };
        assert!(!board.server_balances_splits);
        let sid = &board.identity.session;
        let bid = &board.panes[0].item.id;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let ticket = c.ticket(sid, bid, "terminal").await.unwrap();
        let mut mobile = Data::connect(&server.endpoint, &ticket, LIMIT)
            .await
            .unwrap();
        bytes_until(&mut mobile, b"\"type\":\"child_exited\"").await;
        let offline = mobile.suspend();

        let mut view = mpx::vt::VtScreen::new(1, 1);
        let mut stream = tx.watch(sid, bid).unwrap();
        stream.recv().await.unwrap().unwrap().apply(&mut view);
        assert!(view.snapshot().contains("first-process"));
        let command = vec![
            "/bin/sh".into(),
            "-c".into(),
            "printf second-process; exec /bin/cat".into(),
        ];
        native
            .respawn("shell", false, None, Some(command))
            .await
            .unwrap();

        while !view.snapshot().contains("second-process") {
            stream.recv().await.unwrap().unwrap().apply(&mut view);
        }
        assert!(!view.snapshot().contains("first-process"));
        let after = native.terminal_position("shell").await.unwrap();
        assert_ne!(after.generation, before.generation);
        assert!(offline.resume(&server.endpoint, LIMIT).await.is_err());
        tx.input(sid, bid, "-new-input").unwrap();
        while !view.snapshot().contains("second-process-new-input") {
            stream.recv().await.unwrap().unwrap().apply(&mut view);
        }
        loop {
            let next = c.next_event().await.unwrap();
            let b = &next["payload"]["payload"]["event"]["payload"];
            if b["block_id"] == *bid
                && b["name"] == "process_changed"
                && b["payload"]["foreground"].is_object()
            {
                break;
            }
        }
        drop(tx);
        drop(updates);
        c.close().await;
        server.finish().await;
        native.shutdown().await.unwrap();
    })
    .await
    .unwrap()
}

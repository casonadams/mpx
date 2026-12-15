use super::*;

#[tokio::test]
async fn desktop_transport_rebuilds_after_disconnect_and_refuses_same_name_replacement() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        let open = |pin| {
            Connect {
                endpoints: vec![server.endpoint.clone()],
                pin,
                preferred: None,
                autostart: false,
            }
            .start()
        };
        let (tx, mut updates) = open(None);
        let Some(Update::State(board)) = updates.recv().await else {
            panic!("missing initial view")
        };
        assert_eq!(board.identity.session, sid);
        let mut stream = tx.watch(&sid, &bid).unwrap();
        tx.size(&sid, &bid, 42, 18).unwrap();
        tx.size(&sid, &bid, 88, 20).unwrap();
        for part in ["sh", "ar", "ed"] {
            tx.input(&sid, &bid, part).unwrap();
        }
        let mut pane = mpx::vt::VtScreen::new(1, 1);
        while !pane.snapshot().contains("shared") || pane.grid().cols != 88 {
            stream.recv().await.unwrap().unwrap().apply(&mut pane);
        }
        assert_eq!(pane.grid().rows, 20);
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        assert_eq!(
            term(&mut c, &sid, &bid, "size", json!({})).await["columns"],
            88
        );
        drop(updates);
        while !stream.is_closed() {
            tokio::task::yield_now().await
        }
        assert!(tx.input(&sid, &bid, "lost").is_err());
        let (next, mut updates) = open(Some(board.identity.clone()));
        assert!(
            matches!(updates.recv().await,Some(Update::State(v)) if v.identity==board.identity)
        );
        let mut output = next.watch(&sid, &bid).unwrap();
        let restored = output.recv().await.unwrap().unwrap();
        let mut reopened = mpx::vt::VtScreen::new(1, 1);
        restored.apply(&mut reopened);
        let text = reopened.snapshot();
        assert!(
            text.contains("shared") && !text.contains("lost"),
            "{text:?}"
        );
        next.send(Command::Refresh).unwrap();
        assert!(matches!(updates.recv().await, Some(Update::State(_))));
        drop(updates);
        c.call("session.destroy", json!({"session_id":sid}))
            .await
            .unwrap();
        let (replacement, _, _) = create(&mut c).await;
        assert_ne!(sid, replacement);
        let (_link, mut updates) = open(Some(board.identity.clone()));
        assert!(
            matches!(updates.recv().await,Some(Update::Disconnected(m, _)) if m.contains("changed"))
        );
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn initial_session_is_resolved_before_input_and_selection_refreshes_the_visible_grid() {
    use mpx::rex::workspace::Command;
    timeout(LIMIT, async {
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (first,_,_)=create(&mut c).await;
        let second=c.call("session.create",json!({"label":"backend","initial_windows":[{"window_label":"logs","layout":cat()}]})).await.unwrap();
        let sid=second["session_id"].as_str().unwrap();
        let open=|selector:&str|Connect{
            endpoints:vec![server.endpoint.clone()],pin:None,preferred:Some(selector.to_owned()),autostart:false
        }.start();
        let (_sender,mut missing)=open("missing");
        assert!(matches!(missing.recv().await,Some(Update::Disconnected(reason, _)) if reason.contains("missing")));
        let (tx,mut rx)=open("backend");
        let Some(Update::State(b))=rx.recv().await else {panic!("initial view unavailable")};
        assert_eq!(b.identity.session,sid);
        assert_eq!(b.focused().unwrap().item.id,second["initial_windows"][0]["block_ids"][0]);
        tx.send(Command::Select(first.clone())).unwrap();
        loop {
            match rx.recv().await.unwrap() {
                Update::State(b) if b.identity.session==first=>{
                    assert_eq!(b.windows[0].label,"main");
                    break;
                }
                Update::State(_)=>continue,
                other=>panic!("unexpected update {other:?}")
            }
        }
        tx.send(Command::Refresh).unwrap();
        let Some(Update::State(refreshed))=rx.recv().await else {panic!("no refresh")};
        assert_eq!(refreshed.sessions.len(),2);
        assert_eq!(refreshed.identity.session,first);
        drop(tx);
        c.close().await;
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn initial_tui_retry_keeps_the_session_selector_then_pins_the_result() {
    use mpx::rex::{
        hosts::Profiles,
        tui::{Action, Console, Mode, Phase},
        workspace::Launch,
    };
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut client = server.control().await;
        let _other = create(&mut client).await;
        let launch = Launch {
            host: "Local".into(),
            local: server.endpoint.clone(),
            session: Some("later".into()),
            autostart: false,
        };
        let mut console = Console::launch(
            &Config::default(),
            Profiles::default(),
            launch,
            dir.path().join("hosts"),
            (80, 24),
        )
        .unwrap();
        while console.app.peer("Local").unwrap().phase == Phase::Connecting {
            console.next().await.unwrap();
        }
        assert!(matches!(
            console.app.peer("Local").unwrap().phase,
            Phase::Offline(_)
        ));
        assert!(console.app.board().identity.session.is_empty());
        let result = client
            .call(
                "session.create",
                json!({
                    "label":"later", "initial_windows":[{"layout":cat()}]
                }),
            )
            .await
            .unwrap();
        let sid = result["session_id"].as_str().unwrap();
        client
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        for label in ["later", "renamed"] {
            if label == "renamed" {
                client
                    .call("session.set_label", json!({"session_id":sid,"label":label}))
                    .await
                    .unwrap();
            }
            console.dispatch(Action::Reconnect("Local".into())).unwrap();
            while console.app.peer("Local").unwrap().phase == Phase::Connecting {
                console.next().await.unwrap();
            }
            assert!(console.app.online(), "{}", console.app.notice);
            assert_eq!(console.app.board().identity.session, sid);
            assert_eq!(console.app.board().selected().unwrap().label, label);
            assert_eq!(console.app.mode, Mode::Normal);
        }
        drop(console);
        server.finish().await;
    })
    .await
    .unwrap()
}

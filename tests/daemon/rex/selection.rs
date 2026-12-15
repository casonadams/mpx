use super::*;

#[tokio::test]
async fn picker_lists_identical_labels_and_a_dead_host_without_stealing_size_or_input() {
    use mpx::keys::{Event, KeyCode, KeyEvent, KeyModifiers};
    use mpx::rex::{
        hosts::{Profile, Profiles},
        tui::{Action, App, Console, Phase},
    };
    timeout(LIMIT, async {
        let dir = temp();
        let local = Server::start(&dir.path().join("l"), false).await;
        let remote = Server::start(&dir.path().join("r"), false).await;
        let mut c1 = local.control().await;
        let mut c2 = remote.control().await;
        let (sid1, _, bid1) = create(&mut c1).await;
        let (sid2, _, bid2) = create(&mut c2).await;
        c1.call("session.attach", json!({"session_id":sid1}))
            .await
            .unwrap();
        c2.call("session.attach", json!({"session_id":sid2}))
            .await
            .unwrap();
        let path = dir.path().join("config/peers.json");
        let app = App::new(&Config::default(), Profiles::default(), (103, 30)).unwrap();
        let mut console = Console::new(app, vec![local.endpoint.clone()], path.clone());
        let dead = format!("unix://{}/absent", dir.path().display());
        for (label, ep) in [("lab", remote.endpoint.uri()), ("missing", dead)] {
            let profile = Profile::new(label, &[ep], "").unwrap();
            console.dispatch(Action::Save(None, profile)).unwrap();
        }
        assert_eq!(Profiles::read(&path).unwrap().hosts.len(), 2);
        assert!(console.app.peers.iter().all(|p| p.phase == Phase::Idle));
        console.dispatch(Action::Discover).unwrap();
        while console.app.peers.iter().any(|p| p.phase == Phase::Checking) {
            console.next().await.unwrap();
        }
        assert!(matches!(
            &console.app.peer("missing").unwrap().phase,
            Phase::Offline(_)
        ));
        assert_eq!(
            console
                .app
                .choices()
                .iter()
                .filter(|c| c.label == "dev")
                .count(),
            2
        );
        assert!(console.app.board().identity.session.is_empty());
        let local_choice = console
            .app
            .choices()
            .into_iter()
            .find(|c| c.session.as_ref() == Some(&sid1))
            .unwrap();
        let lab = console
            .app
            .choices()
            .into_iter()
            .find(|c| c.session.as_ref() == Some(&sid2))
            .unwrap();
        for (client, sid) in [(&mut c1, &sid1), (&mut c2, &sid2)] {
            let peers = client
                .call("session.list_clients", json!({"session_id":sid}))
                .await
                .unwrap();
            assert_eq!(peers["clients"].as_array().unwrap().len(), 1);
        }
        console
            .dispatch(Action::Select(local_choice.clone()))
            .unwrap();
        while console.app.peer("Local").unwrap().phase == Phase::Connecting {
            console.next().await.unwrap();
        }
        assert_eq!(console.app.current, "Local");
        console.input(Event::Paste("only-local".into())).unwrap();
        while !console
            .app
            .screen(&bid1)
            .unwrap()
            .0
            .snapshot()
            .contains("only-local")
        {
            console.next().await.unwrap();
        }
        assert_ne!(
            term(&mut c2, &sid2, &bid2, "size", json!({})).await["columns"],
            103
        );
        console.dispatch(Action::Select(lab)).unwrap();
        assert_eq!(console.app.current, "Local");
        while console.app.peer("lab").unwrap().phase == Phase::Connecting {
            console.next().await.unwrap();
        }
        assert_eq!(console.app.current, "lab");
        console.input(Event::Resize(87, 26)).unwrap();
        assert!(console.app.screen(&bid1).is_none());
        console.input(Event::Paste("only-remote".into())).unwrap();
        while !console
            .app
            .screen(&bid2)
            .unwrap()
            .0
            .snapshot()
            .contains("only-remote")
        {
            console.next().await.unwrap();
        }
        assert_eq!(
            term(&mut c2, &sid2, &bid2, "size", json!({})).await["columns"],
            87
        );
        let here = term(&mut c1, &sid1, &bid1, "format", json!({"format":"text"})).await;
        let text = here["content"].as_str().unwrap();
        assert!(text.contains("only-local") && !text.contains("only-remote"));
        let dead = console
            .app
            .choices()
            .into_iter()
            .find(|c| c.peer == "missing")
            .unwrap();
        console.dispatch(Action::Select(dead)).unwrap();
        while console.app.peer("missing").unwrap().phase == Phase::Connecting {
            console.next().await.unwrap();
        }
        assert_eq!(console.app.current, "lab");
        console.dispatch(Action::Forget("missing".into())).unwrap();
        assert!(console.app.peer("missing").is_none());
        assert!(Profiles::read(&path).unwrap().get("missing").is_err());
        c2.call(
            "session.set_label",
            json!({"session_id":sid2,"label":"renamed"}),
        )
        .await
        .unwrap();
        while console.app.board().selected().unwrap().label != "renamed" {
            console.next().await.unwrap();
        }
        let key = |ch, modifiers| Event::Key(KeyEvent::new(KeyCode::Char(ch), modifiers));
        console.input(key('b', KeyModifiers::CONTROL)).unwrap();
        console.input(key('%', KeyModifiers::NONE)).unwrap();
        while console.app.board().panes.len() != 2 {
            console.next().await.unwrap();
        }
        assert_eq!(
            c1.call("session.list_blocks", json!({"session_id":sid1}))
                .await
                .unwrap()["blocks"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        console.input(key('b', KeyModifiers::CONTROL)).unwrap();
        console.input(key('s', KeyModifiers::NONE)).unwrap();
        console.dispatch(Action::Forget("lab".into())).unwrap();
        assert_eq!(console.app.mode, rex::tui::Mode::Picker);
        assert!(console.app.board().identity.session.is_empty());
        assert!(console.app.peer("lab").is_none());
        assert!(console.app.screen(&bid2).is_none());
        console.input(Event::Paste("not-a-command".into())).unwrap();
        console.dispatch(Action::Select(local_choice)).unwrap();
        assert_eq!(console.app.board().identity.session, sid1);
        let local_text = term(&mut c1, &sid1, &bid1, "format", json!({"format":"text"})).await;
        assert!(
            !local_text["content"]
                .as_str()
                .unwrap()
                .contains("not-a-command")
        );
        console.input(key('b', KeyModifiers::CONTROL)).unwrap();
        assert!(!console.input(key('d', KeyModifiers::NONE)).unwrap());
        drop(console);
        assert_eq!(
            c2.call("session.list_blocks", json!({"session_id":sid2}))
                .await
                .unwrap()["blocks"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        c1.close().await;
        c2.close().await;
        remote.finish().await;
        local.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn focus_history_and_ordered_block_actions_use_the_focused_pane() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, first, _) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let second = c
            .call(
                "session.new_window",
                json!({"layout":cat(),"focus":true,"session_id":sid}),
            )
            .await
            .unwrap();
        c.call(
            "session.focus_window",
            json!({"session_id":sid,"window_id":first}),
        )
        .await
        .unwrap();
        let r = c
            .call(
                "focus_history.reverse",
                json!({"session_id":sid,"not_window_id":first}),
            )
            .await
            .unwrap();
        assert_eq!(r["block_id"], second["block_ids"][0]);
        assert_eq!(r["reversed"], true);
        let result = c
            .call(
                "client.action",
                json!({"session_id":sid,"action":format!("{CREATOR}.size")}),
            )
            .await
            .unwrap();
        assert_eq!(result["result"]["owner"], c.welcome["client"]["id"]);
        assert!(!result["ordered_after"].as_str().unwrap().is_empty());
        assert_eq!(
            c.call("focus_history.reverse", json!({"cursor":r["cursor"]}))
                .await
                .unwrap()["reversed"],
            false
        );
        let action = format!("{CREATOR}.reset");
        assert_eq!(
            c.call(
                "client.action",
                json!({"session_id":sid,"action":action,"args":{}})
            )
            .await
            .unwrap_err()
            .status,
            400
        );
        let keymap = c.call("client.keymap", json!({})).await.unwrap();
        assert!(
            keymap["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == action && a.get("args").is_none())
        );
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn shared_zoom_targets_the_window_or_selects_the_block_and_survives_tab_switches() {
    timeout(LIMIT, async {
        let dir=temp();
        let server=Server::start(dir.path(), false).await;
        let mut c=server.control().await;
        let (sid,wid,left)=create(&mut c).await;
        let session=json!({"session_id":sid});
        c.call("session.attach",session.clone()).await.unwrap();
        let split=c.call("session.new_split",json!({"session_id":sid,"anchor_id":left,"direction":"horizontal","side":"after","layout":cat(),"focus":true})).await.unwrap();
        let right=&split["block_ids"][0];
        let second=c.call("session.new_window",json!({"session_id":sid,"layout":cat(),"focus":false})).await.unwrap();
        let other=&second["window_id"];
        let next=&second["block_ids"][0];
        let inactive=c.call("session.zoom_block",json!({"session_id":sid,"window_id":other,"zoom":null})).await.unwrap();
        assert_eq!(inactive["block_id"],*next);
        assert_eq!(inactive["zoomed"],true);
        let focus=c.call("session.view",session.clone()).await.unwrap();
        assert_eq!(focus["active_window_id"],wid);
        assert_eq!(focus["windows"][1]["zoomed_block_id"],*next);
        let both=c.call("session.zoom_block",json!({"session_id":sid,"window_id":wid,"block_id":right})).await.unwrap_err();
        assert_eq!(both.status,400);
        let zoom=c.call("session.zoom_block",session.clone()).await.unwrap();
        assert_eq!(zoom["block_id"],*right);
        assert_eq!(zoom["zoomed"],true);
        for tab in [other,&json!(wid)] {
            c.call("session.focus_window",json!({"session_id":sid,"window_id":tab})).await.unwrap();
        }
        c.call("session.focus_block",json!({"session_id":sid,"block_id":right})).await.unwrap();
        let focus=c.call("session.view",session.clone()).await.unwrap();
        assert_eq!(focus["windows"][0]["zoomed_block_id"],*right);
        assert_eq!(focus["windows"][1]["zoomed_block_id"],*next);
        let swap=c.call("session.zoom_block",json!({"session_id":sid,"block_id":left})).await.unwrap();
        assert_eq!(swap["zoomed"],true);
        assert_eq!(swap["revision"].as_u64(),Some(focus["revision"].as_u64().unwrap()+2));
        let focus=c.call("session.view",session.clone()).await.unwrap();
        assert_eq!(focus["windows"][0]["zoomed_block_id"],left);
        let phone=c.call("session.zoom_block",json!({"session_id":sid,"block_id":next})).await.unwrap();
        assert_eq!(phone["zoomed"],false);
        let focus=c.call("session.view",session).await.unwrap();
        assert_eq!(focus["active_window_id"],*other);
        assert_eq!(focus["windows"][0]["zoomed_block_id"],left);
        assert!(focus["windows"][1]["zoomed_block_id"].is_null());
        server.finish().await;
    }).await.unwrap();
}

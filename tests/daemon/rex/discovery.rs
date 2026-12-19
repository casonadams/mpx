//! Explicit session search never owns a pane. The result pins both
//! identifiers even if another host or server instance uses the same name.
use super::{Connect, LIMIT, Server, Update, create, json, temp, term, timeout};
use mpx::rex::{
    hosts::{Profile, Profiles},
    workspace::Launch,
};

#[tokio::test]
async fn search_is_read_only_and_selecting_a_stale_result_cannot_attach_to_another_host() {
    let search = async {
        let root = temp();
        let local = Server::start(&root.path().join("a"), false).await;
        let remote = Server::start(&root.path().join("b"), false).await;
        let mut a = local.control().await;
        let mut b = remote.control().await;
        let (sid_a, _, _) = create(&mut a).await;
        let (sid_b, _, bid) = create(&mut b).await;
        b.call("session.attach", json!({"session_id":sid_b}))
            .await
            .unwrap();
        let before = term(&mut b, &sid_b, &bid, "size", json!({})).await;
        let profile = Profile::new("Studio", &[remote.endpoint.uri()], "").unwrap();
        let missing = root.path().join("missing");
        let lost = Profile::new("Away", &[format!("unix://{}", missing.display())], "").unwrap();
        let profiles = Profiles {
            hosts: vec![lost, profile],
            ..Profiles::default()
        };
        let launch = Launch {
            local: local.endpoint.clone(),
            host: "Local".into(),
            autostart: true,
            session: None,
        };
        let mut hosts = launch.discover(profiles.clone(), None);
        let mut cards = std::collections::HashMap::new();
        while let Some(item) = hosts.recv().await {
            cards.insert(item.host, item.result);
        }
        assert_eq!(cards.len(), 3);
        assert!(
            cards
                .remove("Away")
                .unwrap()
                .unwrap_err()
                .contains("No server")
        );
        assert!(!missing.exists());
        let here = cards.remove("Local").unwrap().unwrap();
        let there = cards.remove("Studio").unwrap().unwrap();
        assert_eq!(here.sessions[0].label, there.sessions[0].label);
        assert_eq!(here.sessions[0].id, sid_a);
        assert_eq!(there.sessions[0].id, sid_b);
        assert_eq!(term(&mut b, &sid_b, &bid, "size", json!({})).await, before);
        let peer_clients = b
            .call("session.list_clients", json!({"session_id":sid_b}))
            .await
            .unwrap();
        assert_eq!(peer_clients["clients"].as_array().unwrap().len(), 1);

        let mut results = launch.discover(profiles, Some(("Local".to_string(), here)));
        assert_eq!(results.recv().await.unwrap().host, "Local");
        drop(results);

        let mut pin = there.identity;
        pin.session = sid_b;
        let (link, mut events) =
            Connect::for_host("Studio", vec![local.endpoint.clone()], Some(&pin), true).start();
        let Some(Update::Disconnected(message, _)) = events.recv().await else {
            panic!("stale host accepted")
        };
        assert!(message.contains("changed"));
        drop(link);
        let (link, mut events) =
            Connect::for_host("Studio", vec![remote.endpoint.clone()], Some(&pin), true).start();
        assert!(matches!(events.recv().await,Some(Update::State(board)) if board.identity==pin));
        link.detach().await;
        remote.finish().await;
        local.finish().await;
    };
    timeout(LIMIT, search).await.unwrap();
}

#[tokio::test]
async fn dismissing_search_cancels_a_stalled_handshake_immediately() {
    timeout(LIMIT, async {
        let root = temp();
        let stalled = root.path().join("stall");
        let socket = tokio::net::UnixListener::bind(&stalled).unwrap();
        let launch = Launch {
            local: super::Endpoint::Local(stalled.to_string_lossy().into_owned()),
            host: "Local".into(),
            autostart: true,
            session: None,
        };
        let results = launch.discover(Profiles::default(), None);
        let (mut peer, _) = socket.accept().await.unwrap();
        let mut buf = [0; 1024];
        use tokio::io::AsyncReadExt;
        let n = peer.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"GET "));
        drop(results);
        while peer.read(&mut buf).await.unwrap() > 0 {}
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn refresh_keeps_highlight_and_create_requires_the_listed_server_instance() {
    use mpx::{
        config::Config,
        keys::{Event, KeyCode, KeyEvent, KeyModifiers},
        rex::tui::{Action, App, Console, Mode, Phase, Prompt},
    };
    timeout(LIMIT, async {
        let dir=temp();
        let local=Server::start(&dir.path().join("local"),false).await;
        let mut a=local.control().await;
        let (local_session,_,_) = create(&mut a).await;
        let remote = dir.path().join("lab");
        let old=Server::start(&remote,false).await;
        let profile = Profile::new("Lab",&[old.endpoint.uri()],"").unwrap();
        let profiles = Profiles {
            hosts: vec![profile],
            ..Profiles::default()
        };
        let app = App::new(&Config::default(), profiles, (90, 30)).unwrap();
        let mut console = Console::new(app,vec![local.endpoint.clone()],dir.path().join("peers"));
        console.app.index = 1;
        let key = |code| Event::Key(KeyEvent::new(code,KeyModifiers::NONE));
        console.dispatch(Action::Discover).unwrap();
        while console.app.peers.iter().any(|p|p.phase==Phase::Checking){
            console.next().await.unwrap();
        }
        assert_eq!(console.app.choices()[console.app.index].peer,"Lab");
        assert_eq!(console.app.peer("Lab").unwrap().phase,Phase::Available);
        old.finish().await;
        let server=Server::start(&remote,false).await;
        let mut b=server.control().await;
        for (i,name) in ["stale","fresh"].into_iter().enumerate() {
            if i==1 {
                console.dispatch(Action::Discover).unwrap();
                while console.app.peers.iter().any(|p|p.phase==Phase::Checking) {
                    console.next().await.unwrap();
                }
            }
            console.input(key(KeyCode::Char('n'))).unwrap();
            assert_eq!(console.app.mode,Mode::Prompt(Prompt::Create("Lab".into())));
            for ch in name.chars(){
                console.input(key(KeyCode::Char(ch))).unwrap();
            }
            console.input(key(KeyCode::Enter)).unwrap();
            while console.app.peer("Lab").unwrap().phase==Phase::Connecting {
                console.next().await.unwrap();
            }
            let sessions=b.call("session.list",json!({})).await.unwrap();
            assert_eq!(sessions["sessions"].as_array().unwrap().len(),i);
            if i==0 {
                assert!(matches!(&console.app.peer("Lab").unwrap().phase,Phase::Offline(reason) if reason.contains("changed")));
            }else {
                assert_eq!(sessions["sessions"][0]["label"],name);
                assert_eq!(console.app.board().identity.session,sessions["sessions"][0]["session_id"]);
                assert_eq!(console.app.current,"Lab");
            }
        }
        let here=a.call("session.list",json!({})).await.unwrap();
        assert_eq!(here["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(here["sessions"][0]["session_id"], local_session);
        assert_eq!(here["sessions"][0]["label"], "dev");
        #[cfg(unix)]
        {
            let socket = here["sessions"][0]["mpx_native_socket"].as_str().unwrap();
            assert!(std::path::Path::new(socket).is_absolute());
            let mut native = mpx::client::Client::connect(socket).await.unwrap();
            assert_eq!(native.session_tree().await.unwrap().workspace.name, "dev");
        }
        #[cfg(not(unix))]
        assert!(here["sessions"][0].get("mpx_native_socket").is_none());
        drop(console);
        a.close().await;
        b.close().await;
        server.finish().await;
        local.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn reopening_the_host_while_refreshing_never_enters_a_replacement_shell() {
    use mpx::{
        config::Config,
        keys::{Event, KeyCode, KeyEvent, KeyModifiers},
        rex::tui::{Console, Mode, Phase},
    };
    timeout(LIMIT, async {
        let root = temp();
        let old = Server::start(root.path(), false).await;
        let mut remote = old.control().await;
        let (sid, _, _) = create(&mut remote).await;
        let launch = Launch {
            local: old.endpoint.clone(),
            host: "Local".into(),
            autostart: false,
            session: Some("dev".into()),
        };
        let mut c = Console::launch(
            &Config::default(),
            Profiles::default(),
            launch,
            root.path().join("peers"),
            (80, 24),
        )
        .unwrap();
        while !c.app.online() {
            c.next().await.unwrap();
        }
        assert_eq!(c.app.board().identity.session, sid);
        remote.close().await;
        old.finish().await;
        while c.app.online() {
            c.next().await.unwrap();
        }
        let server = Server::start(root.path(), false).await;
        let mut remote = server.control().await;
        let (other, _, _) = create(&mut remote).await;
        assert_ne!(other, sid);
        let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        c.input(key(KeyCode::Char('s'))).unwrap();
        assert_eq!(c.app.peer("Local").unwrap().phase, Phase::Checking);
        c.input(key(KeyCode::Home)).unwrap();
        c.input(key(KeyCode::Enter)).unwrap();
        while !c.app.online() {
            c.next().await.unwrap();
        }
        assert_eq!(c.app.mode, Mode::Picker);
        assert!(c.app.board().identity.session.is_empty());
        c.input(key(KeyCode::Down)).unwrap();
        c.input(key(KeyCode::Enter)).unwrap();
        assert_eq!(c.app.board().identity.session, other);
        assert_eq!(c.app.mode, Mode::Normal);
        drop(c);
        remote.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn choosing_a_listed_session_bypasses_stalled_lookups_and_closes_them() {
    use mpx::{
        config::Config,
        rex::tui::{Action, App, Console, Phase},
    };
    use tokio::io::AsyncReadExt;
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut control = server.control().await;
        let (sid, _, _) = create(&mut control).await;
        let stalled = dir.path().join("slow");
        let listener = tokio::net::UnixListener::bind(&stalled).unwrap();
        let mut profiles = Profiles::default();
        for i in 0..4 {
            let endpoint = format!("unix://{}", stalled.display());
            profiles
                .hosts
                .push(Profile::new(&format!("Offline{i}"), &[endpoint], "").unwrap());
        }
        let app = App::new(&Config::default(), profiles, (80, 24)).unwrap();
        let mut console =
            Console::new(app, vec![server.endpoint.clone()], dir.path().join("peers"));
        console.dispatch(Action::Discover).unwrap();
        while console.app.peer("Local").unwrap().phase == Phase::Checking {
            console.next().await.unwrap();
        }
        let mut stalled = vec![];
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = [0; 1024];
            let n = stream.read(&mut bytes).await.unwrap();
            assert!(bytes[..n].starts_with(b"GET "));
            stalled.push(stream);
        }
        let choice = console
            .app
            .choices()
            .into_iter()
            .find(|r| r.session.as_deref() == Some(&sid))
            .unwrap();
        console.dispatch(Action::Select(choice.clone())).unwrap();
        console.dispatch(Action::Select(choice)).unwrap();
        while !console.app.online() {
            console.next().await.unwrap();
        }
        assert_eq!(console.app.board().identity.session, sid);
        for mut stream in stalled {
            let mut buf = [0; 512];
            while stream.read(&mut buf).await.unwrap() > 0 {}
        }
        drop(console);
        control.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn losing_the_terminal_before_control_allows_new_input_only_after_reconnect() {
    use mpx::{
        config::Config,
        keys::{Event, KeyCode, KeyEvent, KeyModifiers},
        rex::{remote::Endpoint, tui::Console},
        vt::VtScreen,
    };
    use tokio::net::{UnixListener, UnixStream};
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut remote = server.control().await;
        let (sid, _, bid) = create(&mut remote).await;
        remote
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let Endpoint::Local(socket) = server.endpoint.clone() else {
            unreachable!()
        };
        let path = dir.path().join("via");
        let proxy = UnixListener::bind(&path).unwrap();
        let launch = Launch {
            local: Endpoint::Local(path.to_str().unwrap().into()),
            session: Some(sid.clone()),
            host: "Local".into(),
            autostart: false,
        };
        let mut c = Console::launch(
            &Config::default(),
            Profiles::default(),
            launch,
            dir.path().join("peers"),
            (80, 25),
        )
        .unwrap();
        let relay = |mut incoming: UnixStream| {
            let socket = socket.clone();
            async move {
                let mut upstream = UnixStream::connect(socket).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut incoming, &mut upstream).await;
            }
        };
        let mut routes = tokio::task::JoinSet::new();
        let control = routes.spawn(relay(proxy.accept().await.unwrap().0));
        while !c.app.online() {
            c.next().await.unwrap();
        }
        let client = c.app.board().client.clone();
        // Shut just the terminal channel, as can happen when the SSH
        // master is torn down and the two EOFs arrive separately.
        drop(proxy.accept().await.unwrap());
        while !c.app.notice.contains("reconnect") {
            c.next().await.unwrap();
        }
        let mut screen = VtScreen::live(80, 25);
        let key = |ch| Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        c.input(Event::Paste("lost-data".into())).unwrap();
        c.input(key('X')).unwrap();
        screen.feed(&c.app.frame().unwrap());
        assert!(screen.snapshot().contains("Waiting for terminal"));
        control.abort();
        while c.app.online() {
            c.next().await.unwrap();
        }
        c.input(Event::Paste("lost-control".into())).unwrap();
        term(&mut remote, &sid, &bid, "write", json!({"data":"progress"})).await;
        c.input(key('r')).unwrap();
        screen.feed(&c.app.frame().unwrap());
        assert!(screen.snapshot().contains("Reconnecting"));
        for marker in ["progress", "after"] {
            while !screen.snapshot().contains(marker) {
                tokio::select! {
                    inbound=proxy.accept()=>{routes.spawn(relay(inbound.unwrap().0));}
                    update=c.next()=>{
                        update.unwrap();
                        screen.feed(&c.app.frame().unwrap());
                    }
                }
            }
            assert_eq!(c.app.board().client, client);
            assert!(!screen.snapshot().contains("lost-"));
            assert!(!screen.snapshot().contains("Xprogress"));
            assert!(!screen.snapshot().contains("Waiting for terminal"));
            if marker == "progress" {
                c.input(Event::Paste("after".into())).unwrap();
            }
        }
        routes.shutdown().await;
        drop(c);
        remote.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

/// Keep the server and the consumer in process, but control exactly when
/// each of the desktop's SSH channels can open and close.
struct Relay {
    listener: tokio::net::UnixListener,
    upstream: String,
    jobs: tokio::task::JoinSet<()>,
}

impl Relay {
    fn start(dir: &std::path::Path, server: &Server) -> (Self, Connect) {
        use mpx::rex::remote::Endpoint;
        let Endpoint::Local(upstream) = server.endpoint.clone() else {
            unreachable!()
        };
        let path = dir.join("relay");
        let relay = Self {
            listener: tokio::net::UnixListener::bind(&path).unwrap(),
            upstream,
            jobs: tokio::task::JoinSet::new(),
        };
        let client = Connect {
            endpoints: vec![Endpoint::Local(path.to_str().unwrap().into())],
            preferred: None,
            pin: None,
            autostart: false,
        };
        (relay, client)
    }

    async fn open(&mut self) {
        let mut channel = self.listener.accept().await.unwrap().0;
        let mut peer = tokio::net::UnixStream::connect(&self.upstream)
            .await
            .unwrap();
        self.jobs.spawn(async move {
            let _ = tokio::io::copy_bidirectional(&mut channel, &mut peer).await;
        });
    }
}

#[tokio::test]
async fn a_workspace_rewraps_mid_escape_without_another_ssh_channel() {
    use mpx::vt::VtScreen;
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let mut pane = super::cat();
        pane["block"]["options"]["command"] = json!([
            "/bin/sh",
            "-c",
            r#"/bin/stty raw -echo; printf 'abcdefghijklmnopqrstuvwxyz0123456789\033[5;'; exec /bin/cat"#
        ]);
        let created = c
            .call(
                "session.create",
                json!({"label":"read","initial_windows":[{"layout":pane}]}),
            )
            .await
            .unwrap();
        let sid = created["session_id"].as_str().unwrap();
        let bid = created["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        let (mut relay, client) = Relay::start(dir.path(), &server);
        let (tx, mut updates) = client.start();
        relay.open().await;
        assert!(matches!(updates.recv().await, Some(Update::State(b)) if b.identity.session == sid));
        let mut stream = tx.watch(sid, bid).unwrap();
        relay.open().await;
        // Simulate an SSH host at its session limit. Both channels are
        // healthy, but further logins will fail.
        drop(relay.listener);
        let mut view = VtScreen::new(1, 1);
        while !view.snapshot().contains("0123456789") {
            stream.recv().await.unwrap().unwrap().apply(&mut view);
        }
        tx.size(sid, bid, 20, 10).unwrap();
        while view.grid().cols != 20 {
            stream.recv().await.unwrap().unwrap().apply(&mut view);
        }
        assert_eq!(view.grid().line_text(0).unwrap(), "abcdefghijklmnopqrst");
        assert_eq!(view.grid().line_text(1).unwrap(), "uvwxyz0123456789");
        tx.input(sid, bid, "3Hcontinued").unwrap();
        while !view.snapshot().contains("continued") {
            stream.recv().await.unwrap().unwrap().apply(&mut view);
        }
        assert_eq!(view.grid().line_text(4).unwrap(), "  continued");
        tx.size(sid, bid, 71, 15).unwrap();
        tx.input(sid, bid, "!").unwrap();
        while view.grid().cols != 71 || !view.snapshot().contains("continued!") {
            stream.recv().await.unwrap().unwrap().apply(&mut view);
        }
        assert_eq!(view.grid().line_text(0).unwrap(), "abcdefghijklmnopqrstuvwxyz0123456789");
        assert_eq!(view.grid().line_text(4).unwrap(), "  continued!");
        relay.jobs.shutdown().await;
        drop(updates);
        c.close().await;
        server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn a_quick_tab_switch_recovers_when_the_previous_stream_closes_late() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        let (mut relay, client) = Relay::start(dir.path(), &server);
        let (tx, mut updates) = client.start();
        relay.open().await;
        assert!(
            matches!(updates.recv().await, Some(Update::State(b)) if b.identity.session == sid)
        );
        let mut earlier = tx.watch(&sid, &bid).unwrap();
        relay.open().await;
        earlier.recv().await.unwrap().unwrap();

        // The new tab is already visible, but the previous socket has
        // not yet delivered its close. The server rejects the overlap.
        let mut next = tx.watch(&sid, &bid).unwrap();
        relay.open().await;
        relay.jobs.join_next().await.unwrap().unwrap();
        drop(earlier);
        tx.input(&sid, &bid, "typed-once").unwrap();
        let mut terminal = mpx::vt::VtScreen::live(80, 24);
        while !terminal.snapshot().contains("typed-once") {
            tokio::select! {
                _ = relay.open() => (),
                item = next.recv() => item.unwrap().unwrap().apply(&mut terminal),
            }
        }
        tx.input(&sid, &bid, "-after").unwrap();
        while !terminal.snapshot().contains("-after") {
            next.recv().await.unwrap().unwrap().apply(&mut terminal);
        }
        assert_eq!(terminal.snapshot().trim(), "typed-once-after");
        relay.jobs.shutdown().await;
        drop(updates);
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_persistently_duplicate_subscription_cannot_displace_an_active_reader() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        let (tx, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            preferred: None,
            pin: None,
            autostart: false,
        }
        .start();
        assert!(matches!(updates.recv().await, Some(Update::State(_))));
        let mut original = tx.watch(&sid, &bid).unwrap();
        original.recv().await.unwrap().unwrap();
        let mut duplicate = tx.watch(&sid, &bid).unwrap();
        assert!(matches!(duplicate.recv().await, Some(Err(e)) if e.status == 409));
        assert!(duplicate.recv().await.is_none());
        tx.input(&sid, &bid, "still-here").unwrap();
        let mut terminal = mpx::vt::VtScreen::live(80, 24);
        while !terminal.snapshot().contains("still-here") {
            original.recv().await.unwrap().unwrap().apply(&mut terminal);
        }
        drop(updates);
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

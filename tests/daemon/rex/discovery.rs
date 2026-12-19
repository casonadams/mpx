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

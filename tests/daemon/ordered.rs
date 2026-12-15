//! A deliberately slow host. Use independent WebSockets to withhold
//! individual replies and inspect the input a workspace actually sends.
use futures_util::{SinkExt, StreamExt};
use mpx::rex::{
    remote::Endpoint,
    workspace::{Connect, Sender, Update},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::UnixStream, sync::mpsc::Receiver, time::timeout};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};

const LIMIT: Duration = Duration::from_millis(1500);
const PAUSE: Duration = Duration::from_millis(20);
struct Delayed {
    socket: WebSocketStream<UnixStream>,
    send: Sender,
    updates: Receiver<Update>,
    _dir: tempfile::TempDir,
}

impl Delayed {
    async fn start(limit: Option<u64>) -> Self {
        Self::open(limit, false).await
    }

    async fn open(limit: Option<u64>, resize: bool) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("ordered")
            .tempdir_in("/tmp")
            .unwrap();
        let name = dir.path().join("control").to_str().unwrap().to_owned();
        let listener = mpx::ipc::IpcListener::bind(&name).unwrap();
        let (send, updates) = Connect {
            endpoints: vec![Endpoint::Local(name)],
            autostart: false,
            pin: None,
            preferred: None,
        }
        .start();
        let socket = accept(&listener).await;
        let mut host = Self {
            socket,
            send,
            updates,
            _dir: dir,
        };
        host.request().await;
        let mut welcome = json!({"type":"welcome","protocol":"rex.control.v1","client":{"reconnect_token":"test-credential"},"limits":{}});
        if let Some(limit) = limit {
            welcome["limits"]["mpx_ordered_input"] = json!(limit);
        }
        if resize {
            welcome["limits"]["mpx_ordered_resize"] = json!(true);
        }
        host.emit(welcome).await;
        let init = host.request().await;
        host.reply(
            &init,
            json!({"client_id":"client:C","server_status":{"host_id":"machine","instance_id":"one"},
            "attach_all":{"sessions":[{"session_id":"session:T","label":"test"}]},
            "selected_session":{"view":{"session_id":"session:T","label":"test","windows":[]}}}),
        )
        .await;
        let map = host.request().await;
        host.reply(&map, json!({})).await;
        assert!(matches!(host.updates.recv().await, Some(Update::State(_))));
        host
    }

    async fn request(&mut self) -> Value {
        let msg = self
            .socket
            .next()
            .await
            .unwrap()
            .unwrap()
            .into_text()
            .unwrap();
        serde_json::from_str(&msg).unwrap()
    }
    async fn emit(&mut self, body: Value) {
        self.socket
            .send(Message::text(body.to_string()))
            .await
            .unwrap();
    }
    async fn reply(&mut self, request: &Value, payload: Value) {
        self.emit(json!({"type":"response","id":request["id"],"payload":payload}))
            .await;
    }
    fn input(&self, s: &str) {
        self.send.input("session:T", "block:B", s).unwrap();
    }
}

#[tokio::test]
async fn burst_keys_arrive_in_order_up_to_the_limit_and_edits_wait_for_receipts() {
    timeout(LIMIT, async {
        let mut host = Delayed::start(Some(2)).await;
        host.input("a");
        let a = host.request().await;
        host.input("β");
        let b = host.request().await;
        assert_eq!(a["payload"]["args"]["data"], "a");
        assert_eq!(b["payload"]["args"]["data"], "β");
        host.input("c");
        host.send
            .call(
                "session:T",
                "session.zoom_block",
                json!({"block_id":"block:B"}),
            )
            .unwrap();
        assert!(timeout(PAUSE, host.request()).await.is_err());
        host.emit(json!({"type":"event","payload":{"type":"keymap_changed","payload":{}}}))
            .await;
        host.reply(&a, json!({"bytes_written":1})).await;
        let c = host.request().await;
        assert_eq!(c["payload"]["args"]["data"], "c");
        host.reply(&b, json!({"bytes_written":2})).await;
        assert!(timeout(PAUSE, host.request()).await.is_err());
        host.reply(&c, json!({"bytes_written":1})).await;
        let mut methods = Vec::new();
        for _ in 0..2 {
            let r = host.request().await;
            methods.push(r["method"].as_str().unwrap().to_owned());
            host.reply(&r, json!({})).await;
        }
        methods.sort();
        assert_eq!(methods, ["client.keymap", "session.zoom_block"]);
        assert!(matches!(host.updates.recv().await, Some(Update::State(_))));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn ordinary_rex_servers_and_large_pastes_wait_for_delivery() {
    timeout(LIMIT, async {
        for (cap, length) in [(None, 1), (Some(8), 4097)] {
            let mut host = Delayed::start(cap).await;
            host.input(&"a".repeat(length));
            let first = host.request().await;
            host.input("b");
            assert!(timeout(PAUSE, host.request()).await.is_err());
            host.reply(&first, json!({"bytes_written":length})).await;
            assert_eq!(host.request().await["payload"]["args"]["data"], "b");
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn multiple_panes_share_a_round_trip_only_with_ordered_resizes() {
    timeout(LIMIT, async {
        for enabled in [true, false] {
            let mut host = Delayed::open(Some(2), enabled).await;
            host.send.size("session:T", "block:L", 39, 60).unwrap();
            let left = host.request().await;
            assert_eq!(left["payload"]["args"], json!({"columns":39,"rows":60}));
            host.send.size("session:T", "block:R", 83, 20).unwrap();
            if !enabled {
                assert!(timeout(PAUSE, host.request()).await.is_err());
                host.reply(&left, json!({})).await;
            }
            let right = host.request().await;
            assert_eq!(right["payload"]["block_id"], "block:R");
            assert_eq!(right["payload"]["args"]["columns"], 83);
            host.input("x");
            assert!(timeout(PAUSE, host.request()).await.is_err());
            if enabled {
                // A closed pane can reject its last resize. The remaining
                // pane's response and the following key still have distinct IDs.
                host.emit(json!({"type":"response","id":left["id"],"error":{
                    "status":404,"code":"not_found","message":"pane closed"
                }}))
                .await;
            } else {
                host.reply(&right, json!({})).await;
            }
            let write = host.request().await;
            assert_eq!(write["payload"]["args"]["data"], "x");
            if enabled {
                host.reply(&right, json!({})).await;
            }
            host.reply(&write, json!({"bytes_written":1})).await;
            host.send
                .call(
                    "session:T",
                    "session.zoom_block",
                    json!({"block_id":"block:R"}),
                )
                .unwrap();
            let edit = host.request().await;
            assert_eq!(edit["method"], "session.zoom_block");
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_mismatched_resize_acknowledgement_cannot_confirm_a_keypress() {
    timeout(LIMIT, async {
        let mut host = Delayed::open(Some(8), true).await;
        host.send.size("session:T", "block:B", 80, 30).unwrap();
        let _resize = host.request().await;
        host.input("!");
        let write = host.request().await;
        host.reply(&write, json!({"bytes_written":1})).await;
        assert!(matches!(host.updates.recv().await,
            Some(Update::Disconnected(e,_)) if e.contains("resize")));
        assert!(host.send.input("session:T", "block:B", "late").is_err());
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn missing_or_partial_input_receipts_disconnect_without_replaying_keys() {
    timeout(LIMIT,async{
        for partial in [true,false]{
            let mut host=Delayed::start(Some(8)).await;
            host.input("λ");
            let mut first=host.request().await;
            if !partial{first["id"]=json!("wrong")}
            host.reply(&first,json!({"bytes_written":if partial{1}else{2}})).await;
            assert!(matches!(host.updates.recv().await,Some(Update::Disconnected(e, _))if e.contains("input")));
            assert!(host.send.input("session:T","block:B","extra").is_err());
            assert!(matches!(host.socket.next().await,Some(Ok(Message::Close(_)))|None));
        }
    }).await.unwrap();
}

async fn accept(listener: &mpx::ipc::IpcListener) -> WebSocketStream<UnixStream> {
    accept_hdr_async(
        listener.accept().await.unwrap(),
        |_: &Request, mut response: Response| {
            response
                .headers_mut()
                .insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
            Ok(response)
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn reconnect_credentials_are_bound_to_the_original_instance_and_endpoint() {
    use mpx::rex::workspace::Identity;
    use tokio::io::AsyncWriteExt;
    timeout(LIMIT, async {
        let mut host = Delayed::start(None).await;
        host.input("never repeat");
        assert_eq!(
            host.request().await["payload"]["args"]["data"],
            "never repeat"
        );
        host.socket.get_mut().shutdown().await.unwrap();
        let notice = host.updates.recv().await.unwrap();
        assert!(!format!("{notice:?}").contains("test-credential"));
        let Update::Disconnected(_, Some(retry)) = notice else {
            panic!("unexpected update {notice:?}")
        };
        for (name, instance, expect_resume) in [
            ("alternate", "one", false),
            ("control", "another", false),
            ("control", "one", true),
        ] {
            let path = host._dir.path().join(name).to_str().unwrap().to_string();
            let listener = mpx::ipc::IpcListener::bind(&path).unwrap();
            let (send, updates) = Connect {
                endpoints: vec![Endpoint::Local(path)],
                pin: Some(Identity {
                    instance: instance.into(),
                    host: "machine".into(),
                    session: "session:T".into(),
                }),
                autostart: false,
                preferred: None,
            }
            .start_resuming(Some(retry.clone()));
            host.socket = accept(&listener).await;
            host.updates = updates;
            host.send = send;
            let hello = host.request().await;
            assert_eq!(
                hello.get("reconnect_token").and_then(Value::as_str),
                expect_resume.then_some("test-credential")
            );
            host.emit(json!({"type":"welcome","protocol":"rex.control.v1","client":{}}))
                .await;
            let status = host.request().await;
            assert_eq!(status["method"], "server.status");
            assert!(!status.to_string().contains("session:T"));
            assert!(!status.to_string().contains("never repeat"));
            if expect_resume {
                host.reply(&status, json!({"host_id":"machine","instance_id":"one"}))
                    .await;
                let attach = host.request().await;
                assert_eq!(attach["method"], "session.bootstrap");
                assert_eq!(attach["payload"]["preferred_session_id"], "session:T");
                assert!(!attach.to_string().contains("never repeat"));
                // Leave the host before it finishes attaching the client.
                host.updates.close();
            } else {
                host.reply(
                    &status,
                    json!({"host_id":"different","instance_id":"replacement"}),
                )
                .await;
                let Some(Update::Disconnected(reason, _)) = host.updates.recv().await else {
                    panic!("another server accepted after reconnect")
                };
                assert!(reason.contains("changed"), "{reason}");
            }
            assert!(matches!(
                host.socket.next().await,
                Some(Ok(Message::Close(_)))
            ));
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn explicit_detach_delivers_prior_keys_and_sends_a_websocket_close() {
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    timeout(LIMIT, async {
        let mut host = Delayed::start(Some(4)).await;
        host.input("final key");
        let sender = host.send.clone();
        let task = tokio::spawn(async move { sender.detach().await });
        let last = host.request().await;
        assert_eq!(last["payload"]["args"]["data"], "final key");
        host.reply(&last, json!({"bytes_written":9})).await;
        let Some(Ok(Message::Close(Some(frame)))) = host.socket.next().await else {
            panic!("missing close handshake")
        };
        assert_eq!(frame.code, CloseCode::Normal);
        task.await.unwrap();
        assert!(host.send.input("session:T", "block:B", "late").is_err());
        assert!(host.updates.recv().await.is_none());
    })
    .await
    .unwrap();
}

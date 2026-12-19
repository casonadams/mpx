use super::*;

#[tokio::test]
async fn native_viewport_resizes_wait_for_the_phone_to_release_its_grid() {
    use mpx::{client::Client, ipc::endpoint_in};

    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut phone = server.control().await;
        let (sid, _, block) = create(&mut phone).await;
        let payload = json!({"session_id":sid,"block_ids":[block]});
        phone
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();

        let mut native = Client::connect(&endpoint_in(&dir.path().join("s"), "dev"))
            .await
            .unwrap();
        let pane = native.list().await.unwrap()[0].pane_ref();
        native.resize_pane(&pane, 78, 48).await.unwrap();
        let portrait = json!({"columns":48,"rows":39,"cell_width_px":23,"cell_height_px":51});
        term(&mut phone, &sid, &block, "resize", portrait).await;
        phone
            .call("session.own_block", payload.clone())
            .await
            .unwrap();
        native.resize_pane(&pane, 82, 50).await.unwrap();
        native.resize_pane(&pane, 80, 46).await.unwrap();
        let size = term(&mut phone, &sid, &block, "size", json!({})).await;
        assert_eq!(size["owner"], phone.welcome["client"]["id"]);
        assert_eq!(size["columns"], 48);
        assert_eq!(size["rows"], 39);
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (48, 39)
        );

        phone
            .call("session.disown_block", payload.clone())
            .await
            .unwrap();
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (80, 46)
        );
        loop {
            let event = phone.next_event().await.unwrap();
            let display = &event["payload"]["payload"]["event"]["payload"];
            if display["name"] == "size_changed" && display["payload"]["columns"] == 80 {
                assert_eq!(display["payload"]["rows"], 46);
                assert!(display["payload"]["owner"].is_null());
                break;
            }
        }

        phone
            .call("session.own_block", payload.clone())
            .await
            .unwrap();
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (48, 39)
        );
        native.resize_pane(&pane, 91, 31).await.unwrap();

        let mut other = server.control().await;
        other
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        term(
            &mut other,
            &sid,
            &block,
            "resize",
            json!({"columns":64,"rows":28}),
        )
        .await;
        other.call("session.own_block", payload).await.unwrap();
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (64, 28)
        );
        native.resize_pane(&pane, 95, 35).await.unwrap();
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (64, 28)
        );

        phone.close().await;
        other.close().await;
        loop {
            if native.terminal_position(&pane).await.unwrap().size == (95, 35) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn respawning_a_retained_pane_keeps_the_phones_grid() {
    use mpx::{client::Client, ipc::endpoint_in};

    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut phone = server.control().await;
        let mut layout = cat();
        layout["block"]["options"]["exit"]["on_completion"] = json!(false);
        let created = phone
            .call(
                "session.create",
                json!({
                    "label":"dev", "initial_windows":[{"window_label":"main","layout":layout}]
                }),
            )
            .await
            .unwrap();
        let sid = created["session_id"].as_str().unwrap();
        let block = created["initial_windows"][0]["block_ids"][0]
            .as_str()
            .unwrap();
        phone
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let mut native = Client::connect(&endpoint_in(&dir.path().join("s"), "dev"))
            .await
            .unwrap();
        let pane = native.list().await.unwrap()[0].pane_ref();
        native.resize_pane(&pane, 80, 46).await.unwrap();
        phone
            .call(
                "session.own_block",
                json!({"session_id":sid,"block_ids":[block]}),
            )
            .await
            .unwrap();
        term(
            &mut phone,
            sid,
            block,
            "resize",
            json!({"columns":48,"rows":39}),
        )
        .await;

        native.send_input(&pane, "\x04").await.unwrap();
        while native.status(&pane).await.unwrap().is_running() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        native.respawn(&pane, false, None, None).await.unwrap();
        native.resize_pane(&pane, 90, 50).await.unwrap();
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (48, 39)
        );

        phone
            .call(
                "session.disown_block",
                json!({"session_id":sid,"block_ids":[block]}),
            )
            .await
            .unwrap();
        assert_eq!(
            native.terminal_position(&pane).await.unwrap().size,
            (90, 50)
        );
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn mobile_bootstrap_one_use_ticket_snapshot_live_output_resize_and_resume() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let identity = c.call("server.whoami",json!({})).await.unwrap();
        assert!(!identity["account"].as_str().unwrap().is_empty());
        assert_eq!(identity["principal"]["transport"], "unix");
        let (sid,_,bid)=create(&mut c).await;
        let rejected=c.call("session.view",json!({"session_id":sid})).await.unwrap_err();
        assert_eq!(rejected.status,409);
        let reply=c.call("session.bootstrap",json!({"event_scope":"all","preferred_session_id":sid,
            "data_tickets":[{"creator_name":CREATOR,"data_ref_id":"terminal","subprotocol":TERMINAL}]})).await.unwrap();
        assert_eq!(reply["selected_session"]["view"]["session_id"],sid);
        assert_eq!(reply["data_tickets"][0]["block_id"],bid);
        let t=reply["data_tickets"][0]["ticket"].as_str().unwrap();
        let mut stream=Data::connect(&server.endpoint,t,LIMIT).await.unwrap();
        assert!(Data::connect(&server.endpoint,t,LIMIT).await.is_err());
        let checkpoint=bytes_until(&mut stream,b"\"type\":\"resize\"").await;
        assert!(checkpoint.starts_with(b"GHOSTSNP\x01\x00"));
        let nonce=stream.nonce;
        assert!(String::from_utf8_lossy(&checkpoint).contains(&format!("rex1;{nonce};")));
        let owned=c.call("session.own_block",json!({"session_id":sid,"block_ids":[bid],"mode":"take"})).await.unwrap();
        assert_eq!(owned["blocks"][0]["owner"],c.welcome["client"]["id"]);
        term(&mut c,&sid,&bid,"resize",json!({"columns":90,"rows":32})).await;
        bytes_until(&mut stream,b"\"cols\":90").await;
        let count=stream.received;
        let mut resumed=stream.resume(&server.endpoint,LIMIT).await.unwrap();
        assert_eq!((resumed.nonce,resumed.received),(nonce,count));
        term(&mut c,&sid,&bid,"write",json!({"data":"typed-on-iphone"})).await;
        let received=bytes_until(&mut resumed,b"typed-on-iphone").await;
        assert!(!received.starts_with(b"GHOSTSNP"));
        // Model a missing acknowledgement after displaying only part of a frame.
        // The resume cursor counts stream bytes, including earlier resize controls.
        let pos=resumed.received;
        resumed.received-=6;
        let mut resumed=resumed.resume(&server.endpoint,LIMIT).await.unwrap();
        let gap=resumed.next_chunk().await.unwrap().unwrap();
        assert_eq!(&gap[..], &received[received.len()-6..]);
        assert_eq!(resumed.received,pos);
        let formatted=term(&mut c,&sid,&bid,"format",json!({"max_bytes":5})).await;
        assert_eq!(formatted["content"],"typed");
        let rest=term(&mut c,&sid,&bid,"blob_read",json!({"id":formatted["id"],"offset":5})).await;
        assert_eq!(rest["data"],"-on-iphone");
        assert_eq!(rest["eof"],true);
        resumed.close().await;
        c.close().await;
        server.finish().await;
    }).await.unwrap()
}

type TerminalWire = tokio_tungstenite::WebSocketStream<Box<dyn mpx::ipc::AsyncStream>>;

async fn open_terminal_wire(endpoint: &Endpoint, hello: Vec<u8>) -> (TerminalWire, bytes::Bytes) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        client_async,
        tungstenite::{Message, client::IntoClientRequest},
    };

    let transport = endpoint.dial(false).await.unwrap();
    let mut req = "ws://localhost/api/data".into_client_request().unwrap();
    req.headers_mut()
        .insert("Sec-WebSocket-Protocol", TERMINAL.parse().unwrap());
    let (mut wire, _) = client_async(req, transport.stream).await.unwrap();
    wire.send(Message::binary(hello)).await.unwrap();
    let Message::Binary(reply) = wire.next().await.unwrap().unwrap() else {
        panic!("expected terminal handshake");
    };
    (wire, reply)
}

async fn terminal_wire_until(wire: &mut TerminalWire, needle: &[u8]) -> Vec<u8> {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;

    let mut bytes = Vec::new();
    while !bytes.windows(needle.len()).any(|chunk| chunk == needle) {
        match wire.next().await.unwrap().unwrap() {
            Message::Binary(chunk) => bytes.extend_from_slice(&chunk),
            Message::Ping(_) => (),
            msg => panic!("unexpected terminal frame: {msg:?}"),
        }
    }
    bytes
}

async fn suspend_terminal_wire(mut wire: TerminalWire, welcome: &[u8], count: usize) -> Vec<u8> {
    assert_eq!((welcome.len(), welcome[0]), (32, 0x81));
    // A local drop alone does not fence the server's writes to the replay tail.
    wire.get_mut().shutdown().await.unwrap();
    tokio::io::copy(wire.get_mut(), &mut tokio::io::sink())
        .await
        .unwrap();
    let mut hello = vec![2];
    hello.extend_from_slice(&welcome[1..17]);
    hello.extend_from_slice(&(count as u64).to_le_bytes());
    hello
}

#[tokio::test]
async fn mobile_resume_restores_display_changes_before_text_or_requires_a_new_snapshot() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        c.call("session.attach", json!({"session_id": sid}))
            .await
            .unwrap();
        let ticket = c.ticket(&sid, &bid, "terminal").await.unwrap();
        let mut hello = vec![1];
        URL_SAFE_NO_PAD.decode_vec(ticket, &mut hello).unwrap();
        let (mut wire, welcome) = open_terminal_wire(&server.endpoint, hello).await;
        let count = terminal_wire_until(&mut wire, b"\"type\":\"resize\"")
            .await
            .len();
        let resume = suspend_terminal_wire(wire, &welcome, count).await;

        // The user rotates the other device while no output is in flight.
        term(
            &mut c,
            &sid,
            &bid,
            "resize",
            json!({"columns":39,"rows":55,"cell_width_px":9,"cell_height_px":17}),
        )
        .await;
        term(&mut c, &sid, &bid, "set_theme", json!({"scheme":"dark"})).await;
        term(&mut c, &sid, &bid, "write", json!({"data":"after-rotate"})).await;
        let (mut wire, welcome) = open_terminal_wire(&server.endpoint, resume).await;
        let replay = terminal_wire_until(&mut wire, b"after-rotate").await;
        let text = std::str::from_utf8(&replay).unwrap();
        let (metadata, _) = text.split_once("after-rotate").unwrap();
        assert!(metadata.contains("\"cols\":39") && metadata.contains("\"cell_width_px\":9"));
        assert!(metadata.contains("\"scheme\":\"dark\""));
        assert!(!text.contains("GHOSTSNP"));
        let resume = suspend_terminal_wire(wire, &welcome, count + replay.len()).await;

        // Now the PTY writes at the old size and changes width again. The
        // retained bytes by themselves are no longer an unambiguous replay.
        term(
            &mut c,
            &sid,
            &bid,
            "write",
            json!({"data":"-before-next-rotate"}),
        )
        .await;
        loop {
            let screen = term(&mut c, &sid, &bid, "format", json!({})).await;
            if screen["content"]
                .as_str()
                .unwrap()
                .contains("before-next-rotate")
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        term(
            &mut c,
            &sid,
            &bid,
            "resize",
            json!({"columns":81,"rows":25}),
        )
        .await;
        let (mut wire, reply) = open_terminal_wire(&server.endpoint, resume).await;
        assert_eq!(&reply[..], &[0x82, 3], "expected a fresh snapshot");
        tokio::io::copy(wire.get_mut(), &mut tokio::io::sink())
            .await
            .unwrap();
        let ticket = c.ticket(&sid, &bid, "terminal").await.unwrap();
        let mut fresh = Data::connect(&server.endpoint, &ticket, LIMIT)
            .await
            .unwrap();
        let snapshot = bytes_until(&mut fresh, b"\"cols\":81").await;
        assert!(snapshot.starts_with(b"GHOSTSNP"));
        let screen = term(&mut c, &sid, &bid, "format", json!({})).await;
        assert_eq!(screen["content"], "after-rotate-before-next-rotate");
        fresh.close().await;
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_phone_can_resume_an_incomplete_control_before_pending_metadata() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, _) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let mut leaf = cat();
        leaf["block"]["options"]["command"] = json!([
            "/bin/sh",
            "-c",
            r#"/bin/stty raw -echo; printf '\033]2;ready\007'; exec /bin/cat"#
        ]);
        let win = c
            .call(
                "session.new_window",
                json!({"session_id":sid,"layout":leaf}),
            )
            .await
            .unwrap();
        let bid = win["block_ids"][0].as_str().unwrap();
        while term(&mut c, &sid, bid, "title", json!({})).await["title"] != "ready" {
            tokio::task::yield_now().await;
        }
        let t = c.ticket(&sid, bid, "terminal").await.unwrap();
        let mut stream = Data::connect(&server.endpoint, &t, LIMIT).await.unwrap();
        bytes_until(&mut stream, b"\"type\":\"resize\"").await;
        let nonce = stream.nonce;
        term(&mut c, &sid, bid, "write", json!({"data":"begin\x1b[33;4"})).await;
        let before = bytes_until(&mut stream, b"\x1b[33;4").await;
        assert!(before.ends_with(b"begin\x1b[33;4"));
        // The final two bytes of the prefix never reached the phone.
        stream.received -= 2;
        let sleeping = stream.suspend();
        term(&mut c, &sid, bid, "set_theme", json!({"scheme":"light"})).await;
        term(&mut c, &sid, bid, "write", json!({"data":"mY"})).await;
        let mut stream = sleeping.resume(&server.endpoint, LIMIT).await.unwrap();
        assert_eq!(stream.nonce, nonce);
        let wire = bytes_until(&mut stream, b"\"scheme\":\"light\"").await;
        assert!(wire.starts_with(b";4mY\x1b_rex1;"), "{wire:?}");
        assert_eq!(
            term(&mut c, &sid, bid, "format", json!({})).await["content"],
            "beginY"
        );
        stream.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn mobile_clients_can_omit_both_cell_metrics_but_cannot_set_only_one() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let created = c
            .call(
                "session.create",
                json!({"label":"empty","initial_windows":null}),
            )
            .await
            .unwrap();
        assert!(created["session_id"].is_string());
        assert!(created.get("initial_windows").is_none());
        let (sid, _, bid) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        c.call(
            "session.own_block",
            json!({"session_id":sid,"block_ids":[bid],"mode":"take"}),
        )
        .await
        .unwrap();
        term(
            &mut c,
            &sid,
            &bid,
            "resize",
            json!({"columns":83,"rows":20,"cell_width_px":10,"cell_height_px":19}),
        )
        .await;
        term(
            &mut c,
            &sid,
            &bid,
            "resize",
            json!({"columns":39,"rows":60,"cell_width_px":null,"cell_height_px":null}),
        )
        .await;
        for args in [
            json!({"columns":55,"rows":30,"cell_width_px":10}),
            json!({"columns":55,"rows":30,"cell_height_px":22,"cell_width_px":null}),
            json!({"columns":55,"rows":30,"cell_height_px":0,"cell_width_px":8}),
        ] {
            let err = c
                .call(
                    &format!("{CREATOR}.resize"),
                    json!({"session_id":sid,"block_id":bid,"args":args}),
                )
                .await
                .unwrap_err();
            assert_eq!(err.status, 400);
        }
        let size = term(&mut c, &sid, &bid, "size", json!({})).await;
        assert_eq!(
            (size["columns"].as_u64(), size["rows"].as_u64()),
            (Some(39), Some(60))
        );
        assert_eq!(size["cell_width_px"], 10);
        assert_eq!(size["cell_height_px"], 19);
        server.finish().await;
    })
    .await
    .unwrap();
}

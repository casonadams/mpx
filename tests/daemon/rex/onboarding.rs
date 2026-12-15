use super::*;

#[tokio::test]
async fn api_help_is_local_and_browser_origins_are_rejected_before_upgrade() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        for (path, header, expected) in [
            ("/api/help", "", "session.bootstrap"),
            ("/llms.txt", "", "session.new_window"),
            ("/llms.html", "", "session.list"),
            ("/unknown", "", "404 Not Found"),
            (
                "/api/control",
                "ORIGIN: https://invalid.test\r\n",
                "403 Forbidden",
            ),
            ("/api/data", "origin: null\r\n", "403 Forbidden"),
        ] {
            let mut sock = server.endpoint.dial(false).await.unwrap();
            sock.stream
                .write_all(
                    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{header}\r\n").as_bytes(),
                )
                .await
                .unwrap();
            let mut reply = String::new();
            sock.stream.read_to_string(&mut reply).await.unwrap();
            assert!(reply.contains(expected), "{path} {reply}");
        }
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn walkthrough_is_process_free_preserves_steps_and_only_emits_real_changes() {
    use rex::onboarding::{CREATOR as GUIDE, FLAVOR};
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), true).await;
        let mut c = server.control().await;
        let layout = json!({"block":{"flavor":FLAVOR,"options":{"step":"hello"}}});
        let made = c
            .call(
                "session.create",
                json!({"initial_windows":[{"layout":layout}]}),
            )
            .await
            .unwrap();
        let sid = &made["session_id"];
        let bid = &made["initial_windows"][0]["block_ids"][0];
        let ids = json!({"session_id":sid,"block_id":bid});
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let described = c.call("session.describe_block", ids.clone()).await.unwrap();
        assert_eq!(described["block"]["creator_name"], GUIDE);
        assert_eq!(
            described["api"]["events"]["step_changed"]["required"],
            json!(["generation"])
        );
        assert!(described["api"]["methods"].get("write").is_none());
        let mut payload = ids.clone();
        payload["args"] = json!({"data":"hello"});
        assert!(
            c.call(&format!("{CREATOR}.write"), payload.clone())
                .await
                .is_err()
        );
        assert!(
            c.ticket(sid.as_str().unwrap(), bid.as_str().unwrap(), "terminal")
                .await
                .is_err()
        );
        let step = format!("{GUIDE}.set_step");
        payload["args"] = json!({"step":"hello"});
        assert_eq!(
            c.call(&step, payload.clone()).await.unwrap(),
            json!({"step":"hello","generation":0})
        );
        payload["args"] = json!({"step":"settings"});
        let reply = c.call(&step, payload.clone()).await.unwrap();
        assert_eq!(reply, json!({"step":"settings","generation":1}));
        loop {
            let event = c.next_event().await.unwrap();
            let e = &event["payload"]["payload"]["event"]["payload"];
            if e["name"] == "step_changed" {
                assert_eq!(&e["block_id"], bid);
                assert_eq!(e["payload"], reply);
                break;
            }
        }
        let (sender, mut rx) = Connect {
            endpoints: vec![server.endpoint.clone()],
            preferred: None,
            pin: None,
            autostart: false,
        }
        .start();
        let Some(Update::State(b)) = rx.recv().await else {
            panic!("missing setup")
        };
        let pane = b.focused().unwrap();
        assert!(pane.display.is_some());
        let mut screen = mpx::vt::VtScreen::new(70, 12);
        let mut content = sender.watch(&b.identity.session, &pane.item.id).unwrap();
        content.recv().await.unwrap().unwrap().apply(&mut screen);
        assert!(screen.snapshot().contains("Open a new window"));
        drop((sender, rx, content));
        c.close().await;
        server.finish().await;
        let server = Server::start(dir.path(), true).await;
        let mut c = server.control().await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        assert_eq!(
            c.call(&format!("{GUIDE}.state"), ids.clone())
                .await
                .unwrap(),
            reply
        );
        payload["action"] = json!(step);
        payload["args"] = json!({"step":""});
        assert_eq!(
            c.call("client.action", payload).await.unwrap()["result"],
            json!({"generation":2})
        );
        c.call("block.close", ids).await.unwrap();
        server.finish().await;
    })
    .await
    .unwrap()
}

use super::*;

#[tokio::test]
async fn clients_can_share_input_but_only_the_owner_drives_pty_size() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut first, mut second) = (server.control().await, server.control().await);
        let (sid, _, bid) = create(&mut first).await;
        for c in [&mut first, &mut second] {
            c.call("session.attach", json!({"session_id":sid}))
                .await
                .unwrap();
            c.call(
                "session.own_block",
                json!({"session_id":sid,"mode":"request"}),
            )
            .await
            .unwrap();
        }
        term(
            &mut first,
            &sid,
            &bid,
            "resize",
            json!({"columns":100,"rows":36}),
        )
        .await;
        term(
            &mut second,
            &sid,
            &bid,
            "resize",
            json!({"columns":40,"rows":14}),
        )
        .await;
        let actual = term(&mut second, &sid, &bid, "size", json!({})).await;
        assert_eq!(actual["columns"], 100);
        assert_eq!(actual["desired"].as_array().unwrap().len(), 2);
        assert_eq!(actual["owner"], first.welcome["client"]["id"]);
        assert_eq!(
            term(&mut second, &sid, &bid, "write", json!({"data":"x"})).await["bytes_written"],
            1
        );
        first
            .call("session.disown_block", json!({"session_id":sid}))
            .await
            .unwrap();
        let actual = term(&mut second, &sid, &bid, "size", json!({})).await;
        assert_eq!(actual["columns"], 40);
        assert_eq!(actual["owner"], second.welcome["client"]["id"]);
        let mode = term(&mut second, &sid, &bid, "input_mode", json!({})).await;
        assert_eq!(mode["canonical"], true);
        assert_eq!(mode["echo"], true);
        for op in ["clear", "reset"] {
            term(&mut second, &sid, &bid, op, json!({})).await;
        }
        first.close().await;
        second.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

async fn lifecycle_event(c: &mut Control, kind: &str, field: &str, expected: &Value) -> Value {
    loop {
        let frame = c.next_event().await.unwrap();
        let event = &frame["payload"]["payload"]["event"];
        if event["type"] == kind && &event["payload"][field] == expected {
            return event["payload"].clone();
        }
    }
}

#[tokio::test]
async fn a_lost_clients_claim_size_and_scripts_survive_until_a_normal_close() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut desktop, mut phone) = (server.control().await, server.control().await);
        let (sid,_,bid) = create(&mut desktop).await;
        let desktop_id = desktop.welcome["client"]["id"].clone();
        let phone_id = phone.welcome["client"]["id"].clone();
        let token = phone.welcome["client"]["reconnect_token"].as_str().unwrap().to_string();
        for (c,cols) in [(&mut desktop,111),(&mut phone,41)] {
            c.call("session.attach",json!({"session_id":sid})).await.unwrap();
            c.call("session.own_block",json!({"session_id":sid})).await.unwrap();
            term(c,&sid,&bid,"resize",json!({"columns":cols,"rows":33})).await;
        }
        phone.call("client.set_script",json!({"scripts":[{"name":"phone.lua","source":r#"rex.bind("ctrl+b>g",function() return true end)"#}]})).await.unwrap();
        drop(phone);
        let notice = lifecycle_event(&mut desktop,"client_connection_changed","client_id",&phone_id).await;
        assert_eq!(notice["connection_state"],"lost");
        assert!(notice["connection_lost_at"].is_string());
        let change = lifecycle_event(&mut desktop,"block_owner_changed","reason",&json!("lost")).await;
        assert_eq!(change["owner"], desktop_id);
        assert_eq!(change["previous"],phone_id);
        let state = desktop.call("client.inspect",json!({"client_id":phone_id})).await.unwrap();
        assert_eq!(state["client"]["connection_lost_at"],notice["connection_lost_at"]);
        let lost = term(&mut desktop,&sid,&bid,"size",json!({})).await;
        assert_eq!(lost["columns"],111);
        assert_eq!(lost["desired"].as_array().unwrap().len(),2);

        let mut resumed = server.endpoint.dial(false).await.unwrap().resume_control(LIMIT,"app",Some(&token)).await.unwrap();
        let client=&resumed.welcome["client"];
        assert_eq!(client["id"],phone_id);
        assert_eq!(client["resumed"],true);
        assert_ne!(client["reconnect_token"],token);
        let back = lifecycle_event(&mut desktop,"client_connection_changed","client_id",&phone_id).await;
        assert_eq!(back["connection_state"],"connected");
        assert!(back.get("connection_lost_at").is_none());
        let change = lifecycle_event(&mut desktop,"block_owner_changed","reason",&json!("restore")).await;
        assert_eq!(change["owner"],phone_id);
        let state=term(&mut resumed,&sid,&bid,"size",json!({})).await;
        assert_eq!(state["columns"],41);
        assert_eq!(resumed.call("client.keymap",json!({})).await.unwrap()["bindings"][0]["action"],"client.key.forward");
        resumed.close().await;
        let change = lifecycle_event(&mut desktop,"block_owner_changed","reason",&json!("disconnect")).await;
        assert_eq!(change["owner"],desktop_id);
        let left=lifecycle_event(&mut desktop,"client_disconnected","client_id",&phone_id).await;
        assert_eq!(left["principal"]["transport"],"unix");
        assert!(desktop.call("client.inspect",json!({"client_id":phone_id})).await.is_err());
        assert_eq!(term(&mut desktop,&sid,&bid,"size",json!({})).await["desired"].as_array().unwrap().len(),1);
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn a_lost_clients_claims_expire_even_without_another_login() {
    let dir = temp();
    let phase = Duration::from_millis(830);
    let (server, mut desktop, sid, bid, id, token) = timeout(phase, async {
        let server = Server::start(dir.path(), false).await;
        let (mut desktop, mut phone) = (server.control().await, server.control().await);
        let (sid, _, bid) = create(&mut desktop).await;
        let id = phone.welcome["client"]["id"].clone();
        let token = phone.welcome["client"]["reconnect_token"]
            .as_str()
            .unwrap()
            .to_string();
        for client in [&mut desktop, &mut phone] {
            client
                .call("session.attach", json!({"session_id":sid}))
                .await
                .unwrap();
        }
        phone
            .call("session.own_block", json!({"session_id":sid}))
            .await
            .unwrap();
        term(
            &mut phone,
            &sid,
            &bid,
            "resize",
            json!({"columns":39,"rows":57}),
        )
        .await;
        drop(phone);
        lifecycle_event(&mut desktop, "client_connection_changed", "client_id", &id).await;
        let listed = desktop
            .call("session.list_clients", json!({"session_id":sid}))
            .await
            .unwrap();
        assert!(
            listed["clients"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["client_id"] == id && x["connection_state"] == "lost")
        );
        (server, desktop, sid, bid, id, token)
    })
    .await
    .unwrap();
    // Only the server's monotonic clock advances. No wall-clock sleep.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    tokio::time::resume();
    timeout(phase, async {
        lifecycle_event(&mut desktop, "client_disconnected", "client_id", &id).await;
        let state = term(&mut desktop, &sid, &bid, "size", json!({})).await;
        assert_eq!(state["desired"], json!([]));
        let fresh = server
            .endpoint
            .dial(false)
            .await
            .unwrap()
            .resume_control(LIMIT, "app", Some(&token))
            .await
            .unwrap();
        assert_ne!(fresh.welcome["client"]["id"], id);
        assert_ne!(fresh.welcome["client"]["resumed"], true);
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn interrupting_a_reconnect_keeps_the_last_confirmed_token_until_the_first_request() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut desktop, mut phone) = (server.control().await, server.control().await);
        let (sid, _, _) = create(&mut desktop).await;
        for control in [&mut desktop, &mut phone] {
            control
                .call("session.attach", json!({"session_id":sid}))
                .await
                .unwrap();
        }
        let id = phone.welcome["client"]["id"].clone();
        let key = phone.welcome["client"]["reconnect_token"]
            .as_str()
            .unwrap()
            .to_owned();
        drop(phone);
        for confirmed in [false, true] {
            let lost =
                lifecycle_event(&mut desktop, "client_connection_changed", "client_id", &id).await;
            assert_eq!(lost["connection_state"], "lost");
            let mut again = server
                .endpoint
                .dial(false)
                .await
                .unwrap()
                .resume_control(LIMIT, "app", Some(&key))
                .await
                .unwrap();
            assert_eq!(again.welcome["client"]["id"], id);
            let up =
                lifecycle_event(&mut desktop, "client_connection_changed", "client_id", &id).await;
            assert_eq!(up["connection_state"], "connected");
            if confirmed {
                again.call("session.list", json!({})).await.unwrap();
            }
            drop(again);
        }
        lifecycle_event(&mut desktop, "client_connection_changed", "client_id", &id).await;
        let stale = server
            .endpoint
            .dial(false)
            .await
            .unwrap()
            .resume_control(LIMIT, "app", Some(&key))
            .await
            .unwrap();
        assert_ne!(stale.welcome["client"]["id"], id);
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn detaching_revokes_the_clients_data_and_tickets_without_disturbing_a_second_device() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let (mut desktop, mut phone) = (server.control().await, server.control().await);
        let (sid, _, bid) = create(&mut desktop).await;
        let mut streams = vec![];
        for control in [&mut desktop, &mut phone] {
            control
                .call("session.attach", json!({"session_id":sid}))
                .await
                .unwrap();
            let t = control.ticket(&sid, &bid, "terminal").await.unwrap();
            let mut stream = Data::connect(&server.endpoint, &t, LIMIT).await.unwrap();
            bytes_until(&mut stream, b"\"type\":\"resize\"").await;
            streams.push(stream);
        }
        let mut mobile = streams.pop().unwrap();
        let mut other = streams.pop().unwrap();
        let t = phone.ticket(&sid, &bid, "terminal").await.unwrap();
        phone
            .call("session.detach", json!({"session_id":sid}))
            .await
            .unwrap();
        assert!(
            mobile
                .next_chunk()
                .await
                .unwrap_err()
                .message
                .contains("data provider canceled")
        );
        assert!(Data::connect(&server.endpoint, &t, LIMIT).await.is_err());
        assert!(mobile.resume(&server.endpoint, LIMIT).await.is_err());
        term(
            &mut desktop,
            &sid,
            &bid,
            "write",
            json!({"data":"still here\n"}),
        )
        .await;
        bytes_until(&mut other, b"still here").await;
        desktop.close().await;
        while let Ok(Some(_)) = other.next_chunk().await {}
        assert!(other.resume(&server.endpoint, LIMIT).await.is_err());
        server.finish().await;
    })
    .await
    .unwrap();
}

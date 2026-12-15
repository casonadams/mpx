use super::*;

#[tokio::test]
async fn only_the_client_that_received_a_request_can_reply_and_late_answers_are_rejected() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut caller=server.control().await;
        let mut target=server.control().await;
        let mut third=server.control().await;
        let src=caller.welcome["client"]["id"].clone();
        let dst=target.welcome["client"]["id"].clone();
        let data=json!({"client_id":dst,"action":"pane.split","origin":"cli","args":{"direction":"vertical"},"timeout_ms":800});
        let (result,())=tokio::join!(caller.call("client.perform",data.clone()),async{
            let e=target.next_event().await.unwrap();
            let event=&e["payload"];
            assert_eq!(event["type"],"client_perform_requested");
            let p=&event["payload"];
            assert_eq!(p["requester"]["client_id"],src);
            assert_eq!(p["args"]["direction"],"vertical");
            let reply=json!({"call_id":p["call_id"],"result":{"opened":true}});
            assert_eq!(third.call("client.reply",reply.clone()).await.unwrap_err().code,"not_found");
            target.call("client.reply",reply.clone()).await.unwrap();
            assert_eq!(target.call("client.reply",reply).await.unwrap_err().code,"not_found");
        });
        assert_eq!(result.unwrap(),json!({"result":{"opened":true},"performed_by":dst}));
        let (refused,())=tokio::join!(caller.call("client.perform",data.clone()),async{
            let e=target.next_event().await.unwrap();
            let reply=json!({"call_id":e["payload"]["payload"]["call_id"],"error":{"code":"refused","message":"unavailable in this view"}});
            target.call("client.reply",reply).await.unwrap();
        });
        assert_eq!(refused.unwrap_err().code,"refused");
        let mut short=data.clone();
        short["timeout_ms"]=json!(25);
        assert_eq!(caller.call("client.perform",short).await.unwrap_err().code,"timeout");
        let late=target.next_event().await.unwrap();
        assert_eq!(target.call("client.reply",json!({"call_id":late["payload"]["payload"]["call_id"]})).await.unwrap_err().status,404);
        let (gone,())=tokio::join!(caller.call("client.perform",data),async{
            target.next_event().await.unwrap();
            target.close().await;
        });
        assert_eq!(gone.unwrap_err().code,"client_unavailable");
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn scripts_are_client_scoped_and_a_failed_reload_preserves_registered_actions() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let mut other = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let path = dir.path().join("init.lua");
        std::fs::write(
            &path,
            r#"
            rex.action{name="rename",title="Rename",run=function(ctx,args)
                assert(rex.session.set_label{label=args.name})
                rex.client.queue("pane.zoom")
                return ctx.block_id
            end}
        "#,
        )
        .unwrap();
        assert_eq!(
            c.call("server.config_reload", json!({})).await.unwrap()["generation"],
            2
        );
        std::fs::write(&path, "not valid lua!").unwrap();
        let r = c.call("server.config_reload", json!({})).await.unwrap();
        assert_eq!(r["generation"], 2);
        assert_eq!(r["diagnostics"][0]["severity"], "error");
        let r = c
            .call(
                "client.action",
                json!({"action":"rename","session_id":sid,"args":{"name":"work"}}),
            )
            .await
            .unwrap();
        assert_eq!(r["result"], bid);
        assert_eq!(r["client_actions"][0]["action"], "pane.zoom");
        assert_eq!(
            other.call("session.list", json!({})).await.unwrap()["sessions"][0]["label"],
            "work"
        );
        let script = r#"rex.bind("ctrl+b>g",function(ctx,ev)
            assert(rex.session.set_label{label="from-key"})
            return true
        end)"#;
        let r = c
            .call(
                "client.set_script",
                json!({"scripts":[{"name":"client.lua","source":script}]}),
            )
            .await
            .unwrap();
        assert_eq!(r["bindings"], json!(["ctrl+b>g"]));
        assert!(
            c.call(
                "client.set_script",
                json!({"scripts":[{"name":"bad.lua","source":"error('failed')"}]})
            )
            .await
            .is_err()
        );
        assert_eq!(
            c.call("client.keymap", json!({})).await.unwrap()["bindings"][0]["action"],
            "client.key.forward"
        );
        assert_eq!(
            other.call("client.keymap", json!({})).await.unwrap()["bindings"],
            json!([])
        );
        let key = rex::input::key_event("g", "press").unwrap();
        let r = c
            .call(
                "client.key",
                json!({"session_id":sid,"prefix":["ctrl+b"],"key":key}),
            )
            .await
            .unwrap();
        assert_eq!(r["handled"], true);
        assert_eq!(
            other.call("session.list", json!({})).await.unwrap()["sessions"][0]["label"],
            "from-key"
        );
        c.close().await;
        other.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn perform_scopes_layout_edits_to_the_front_workspace() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        let (tx, mut rx) = Connect {
            endpoints: vec![server.endpoint.clone()],
            pin: None,
            preferred: Some(sid.clone()),
            autostart: false,
        }
        .start();
        let Some(Update::State(board)) = rx.recv().await else {
            panic!("no initial board")
        };
        let id = &board.client;
        let v = c
            .call("client.inspect", json!({"client_id":id}))
            .await
            .unwrap();
        assert!(
            v["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == "pane.split")
        );
        let r = c
            .call(
                "client.perform",
                json!({"client_id":id,"session_id":sid,"block_id":bid,
            "action":"pane.split","args":{"direction":"left"}}),
            )
            .await
            .unwrap();
        assert_eq!(r["performed_by"], *id);
        let Some(Update::State(next)) = rx.recv().await else {
            panic!("missing updated panes")
        };
        assert_eq!(next.panes.len(), 2);
        assert!(next.panes.iter().find(|p| p.item.id == bid).unwrap().rect[0] > 0.4);
        let err = c
            .call(
                "client.perform",
                json!({"client_id":id,"action":"local.exec"}),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "not_supported");
        let refused=c.call("client.perform",json!({"client_id":id,"action":"client.url.open","args":{"url":"file:///private/file"}})).await.unwrap_err();
        assert_eq!(refused.code,"refused");
        assert!(rx.try_recv().is_err());
        drop(tx);
        drop(rx);
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn reloading_shortcuts_updates_the_open_workspace_and_runs_queued_actions_in_order() {
    use mpx::rex::workspace::{KeyState, Stroke};
    use std::time::Instant;
    timeout(LIMIT, async {
        let dir = temp();
        let path = dir.path().join("init.lua");
        let script = r#"
            rex.action{name="tag", title="Tag pane",run=function(ctx,args)
                assert(rex.session.set_label{label=args.label})
                rex.client.queue("client.tab.goto",{index=2})
                rex.client.queue("pane.zoom")
            end}
            rex.bind("ctrl+g","tag",{label="tagged"})
        "#;
        std::fs::write(&path, script).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, _) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let second = c
            .call(
                "session.new_window",
                json!({"session_id":sid,"layout":cat(),"focus":false}),
            )
            .await
            .unwrap();
        let (tx, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            pin: None,
            preferred: Some(sid.clone()),
            autostart: false,
        }
        .start();
        let Some(Update::State(view)) = updates.recv().await else {
            panic!("missing view")
        };
        let mut state = KeyState::default();
        let Stroke::Send(cmd) = state.press(&view, "ctrl+g", false, Instant::now()).unwrap() else {
            panic!("binding missing")
        };
        tx.send(cmd).unwrap();
        loop {
            let update = updates.recv().await.unwrap();
            let Update::State(b) = update else {
                panic!("{update:?}")
            };
            if b.zoomed {
                assert_eq!(b.selected().unwrap().label, "tagged");
                assert_eq!(b.active, second["window_id"]);
                break;
            }
        }
        std::fs::write(&path, r#"rex.bind("ctrl+z", "pane.zoom")"#).unwrap();
        c.call("server.config_reload", json!({})).await.unwrap();
        loop {
            let update = updates.recv().await.unwrap();
            let Update::State(b) = update else {
                panic!("{update:?}")
            };
            if !b.shortcuts.actions.is_empty() {
                continue;
            }
            assert!(matches!(
                state.press(&b, "ctrl+g", false, Instant::now()).unwrap(),
                Stroke::Pass
            ));
            let Stroke::Send(cmd) = state.press(&b, "ctrl+z", false, Instant::now()).unwrap()
            else {
                panic!("replacement binding missing")
            };
            tx.send(cmd).unwrap();
            break;
        }
        loop {
            let update = updates.recv().await.unwrap();
            let Update::State(b) = update else {
                panic!("{update:?}")
            };
            if !b.zoomed && b.active == second["window_id"] {
                break;
            }
        }
        drop(updates);
        server.finish().await;
    })
    .await
    .unwrap();
}

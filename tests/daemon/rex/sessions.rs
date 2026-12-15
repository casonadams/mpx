use super::*;

#[tokio::test]
async fn saved_labels_and_ids_survive_restart_but_live_ownership_and_deleted_sessions_do_not() {
    timeout(LIMIT, async {
        let dir = temp();
        let first = Server::start(dir.path(), true).await;
        let mut c = first.control().await;
        let (sid, window, bid) = create(&mut c).await;
        let status = c.call("server.status", json!({})).await.unwrap();
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        c.call(
            "session.set_block_label",
            json!({"session_id":sid,"block_id":bid,"label":"kept"}),
        )
        .await
        .unwrap();
        c.call("session.own_block", json!({"session_id":sid}))
            .await
            .unwrap();
        c.close().await;
        first.finish().await;
        let second = Server::start(dir.path(), true).await;
        let mut c = second.control().await;
        let boot = c
            .call(
                "session.bootstrap",
                json!({"event_scope":"session","attach_session_ids":[sid]}),
            )
            .await
            .unwrap();
        assert_eq!(boot["server_status"]["host_id"], status["host_id"]);
        assert_ne!(boot["server_status"]["instance_id"], status["instance_id"]);
        let w = &boot["attached_sessions"][0]["view"]["windows"][0];
        assert_eq!(w["window_id"], window, "{boot}");
        let b = &w["layers"][0]["blocks"][0];
        assert_eq!(b["label"], "kept");
        assert_eq!(b["block_id"], bid);
        assert!(b["owner"].is_null());
        c.call("session.destroy", json!({"session_id":sid}))
            .await
            .unwrap();
        c.close().await;
        second.finish().await;
        let third = Server::start(dir.path(), true).await;
        let mut c = third.control().await;
        assert_eq!(
            c.call("session.list", json!({})).await.unwrap(),
            json!({"sessions":[]})
        );
        c.close().await;
        third.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn concurrent_creation_retries_return_one_process_and_limits_precede_mutations() {
    timeout(LIMIT, async{
        let dir=temp();
        let server=Server::limited(dir.path(),false,rex::Limits{sessions:2,windows:2,panes:1,blocks:2}).await;
        let mut a=server.control().await;
        let mut b=server.control().await;
        let req=json!({"label":"one","initial_windows":[{"layout":cat()}],"idempotency_key":"once"});
        let (x,y)=tokio::join!(a.call("session.create",req.clone()),b.call("session.create",req));
        let x=x.unwrap();
        assert_eq!(x,y.unwrap());
        let sid=&x["session_id"];
        let block=&x["initial_windows"][0]["block_ids"][0];
        a.call("session.attach",json!({"session_id":sid})).await.unwrap();
        let bad=a.call("session.new_split",json!({"session_id":sid,"direction":"horizontal","anchor_id":block,"side":"after","layout":cat()})).await.unwrap_err();
        assert!(bad.message.contains("pane limit"),"{bad}");
        let req=json!({"session_id":sid,"layout":cat(),"idempotency_key":"again"});
        let second=a.call("session.new_window",req.clone()).await.unwrap();
        assert_eq!(a.call("session.new_window",req).await.unwrap(),second);
        assert_eq!(a.call("session.new_window",json!({"session_id":sid,"layout":cat()})).await.unwrap_err().status,409);
        let second=a.call("session.create",json!({"label":"empty"})).await.unwrap();
        assert_eq!(a.call("session.create",json!({"label":"third"})).await.unwrap_err().status,409);
        let empty=&second["session_id"];
        a.call("session.attach",json!({"session_id":empty})).await.unwrap();
        assert_eq!(a.call("session.new_window",json!({"session_id":empty,"layout":cat()})).await.unwrap_err().status,409);
        assert_eq!(a.call("session.list_blocks",json!({"session_id":empty})).await.unwrap()["blocks"],json!([]));
        let list=a.call("session.list",json!({})).await.unwrap();
        assert_eq!(list["sessions"][0]["session_id"],*sid);
        a.call("session.move",json!({"session_id":empty,"before_session_id":sid})).await.unwrap();
        let list=b.call("session.list",json!({})).await.unwrap();
        assert_eq!(list["sessions"][0]["session_id"],*empty);
        assert_eq!(list["sessions"].as_array().unwrap().len(),2);
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn saved_hosts_and_session_order_survive_restart_without_connecting_or_repeating_puts() {
    timeout(LIMIT, async{
        let dir=temp();
        let server=Server::start(dir.path(),true).await;
        let mut a=server.control().await;
        let hash=a.call("hosts.list",json!({})).await.unwrap()["hash"].clone();
        let entry=a.call("hosts.put",json!({"host":{"label":"offline","endpoints":["ssh://me@offline.invalid:2222"],"extra":{"tag":"a"}}})).await.unwrap();
        let key=&entry["host"]["id"];
        assert_ne!(entry["hash"],hash);
        assert_eq!(a.call("hosts.put",entry.clone()).await.unwrap(),entry);
        for invalid in [json!({"label":"Offline","endpoints":["another"]}),json!({"label":"new","endpoints":["ssh://-f"]})] {
            assert!(a.call("hosts.put",json!({"host":invalid})).await.is_err());
        }
        let (sid,_,_)=create(&mut a).await;
        a.call("session.attach",json!({"session_id":sid})).await.unwrap();
        let new=a.call("session.create",json!({"label":"other","initial_windows":[{"layout":cat()}]})).await.unwrap();
        a.call("session.move",json!({"session_id":sid})).await.unwrap();
        a.close().await;
        server.finish().await;
        let server=Server::start(dir.path(),true).await;
        let mut a=server.control().await;
        let order=a.call("session.list",json!({})).await.unwrap();
        assert_eq!(order["sessions"][0]["session_id"],new["session_id"]);
        assert_eq!(order["sessions"][1]["session_id"],sid);
        let listed=a.call("hosts.list",json!({})).await.unwrap();
        assert_eq!(listed["hosts"][0],entry["host"]);
        let removed=a.call("hosts.remove",json!({"id":key})).await.unwrap();
        assert_eq!(removed,json!({"hash":hash,"removed":true}));
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn idle_stop_ignores_its_own_connection_but_respects_other_clients() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut request = server.control().await;
        let mut viewer = server.control().await;
        let denied = request
            .call("server.stop", json!({"if_idle":true}))
            .await
            .unwrap_err();
        assert_eq!(denied.status, 409);
        assert_eq!(
            viewer.call("session.list", json!({})).await.unwrap()["sessions"],
            json!([])
        );
        viewer.close().await;
        loop {
            let peers = request.call("client.list", json!({})).await.unwrap();
            if peers["clients"].as_array().unwrap().len() == 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
        request
            .call("server.stop", json!({"if_idle":true}))
            .await
            .unwrap();
        request.close().await;
        server.task.await.unwrap().unwrap();
        assert!(server.endpoint.dial(false).await.is_err());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn launch_options_apply_before_exec_and_initial_text_is_not_replayed_on_restore() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),true).await;
        let mut c=server.control().await;
        let marker=dir.path().join("executions");
        let script=r#"echo once >> "$MARKER"; printf 'path=%s count=%s tmp=[%s]\n' "$PATH" "$COUNT" "$TMPDIR"; /bin/stty size; read text; printf 'reply-%s\n' "$text"; exec /bin/cat"#;
        let options=json!({"shell":"/bin/sh","args":["-c",script],"env":{"MARKER":marker,"COUNT":57,"TMPDIR":false,"PATH":"/bin"},
            "path_prepend":["/one","/two"],"size":{"columns":87,"rows":29,"cell_width_px":9,"cell_height_px":17},
            "initial_input":"first\n","theme":{"scheme":"dark","cursor":"00ffee"}});
        let made=c.call("session.create",json!({"initial_windows":[{"layout":{"block":{"flavor":SHELL,"options":options}}}]})).await.unwrap();
        let sid=made["session_id"].as_str().unwrap();
        let bid=made["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        let size=term(&mut c,sid,bid,"size",json!({})).await;
        assert_eq!(size["cell_width_px"],9);
        assert_eq!(size["cell_height_px"],17);
        loop {
            let v=term(&mut c,sid,bid,"format",json!({"trim":true})).await;
            let content=v["content"].as_str().unwrap();
            if content.contains("reply-first"){
                assert!(content.contains("path=/one:/two:/bin count=57 tmp=[]"),"{content}");
                assert!(content.contains("29 87"),"{content}");
                break
            }
            tokio::task::yield_now().await;
        }
        let bad=c.call(&format!("{CREATOR}.set_theme"),json!({"session_id":sid,"block_id":bid,"args":{"foreground":"red"}})).await.unwrap_err();
        assert_eq!(bad.status,400);
        term(&mut c,sid,bid,"set_theme",json!({"scheme":"light","foreground":"#aaff00"})).await;
        c.close().await;
        server.finish().await;
        let server=Server::start(dir.path(),true).await;
        let mut c=server.control().await;
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        term(&mut c,sid,bid,"write",json!({"data":"echo reply-$COUNT\n"})).await;
        loop{
            let v=term(&mut c,sid,bid,"format",json!({"trim":true})).await;
            if v["content"].as_str().unwrap().contains("reply-57"){break}
            tokio::task::yield_now().await;
        }
        assert_eq!(std::fs::read_to_string(marker).unwrap(),"once\n");
        server.finish().await
    }).await.unwrap();
}

#[tokio::test]
async fn brief_commands_remain_inspectable_unless_the_threshold_is_disabled() {
    timeout(LIMIT, async {
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (sid,_,_)=create(&mut c).await;
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        for (threshold,remain,code) in [(10_000,true,0),(10_000,true,7),(0,false,7),(0,false,0)] {
            let options=json!({"shell":"none","command":["/bin/sh","-c",format!("echo result; exit {code}")],"exit":{"quick_exit_threshold_ms":threshold}});
            let made=c.call("session.new_window",json!({"session_id":sid,"layout":{"block":{"flavor":SHELL,"options":options}}})).await.unwrap();
            let bid=made["block_ids"][0].as_str().unwrap();
            loop{
                let frame=c.next_event().await.unwrap();
                let event=&frame["payload"]["payload"]["event"]["payload"];
                if event["block_id"]==bid && event["name"]=="child_exited" {
                    assert_eq!(event["payload"]["exit_code"],code);
                    break
                }
            }
            if remain {
                let capture=term(&mut c,&sid,bid,"format",json!({"trim":true})).await;
                assert_eq!(capture["content"],"result");
                let status=term(&mut c,&sid,bid,"process",json!({})).await;
                assert_eq!(status["last_exit"]["exit_code"],code);
                let ports=term(&mut c,&sid,bid,"ports",json!({})).await;
                assert_eq!(ports,json!({"ports":[],"processes":[],"status":"unsupported"}));
            } else {
                loop {
                    let frame=c.next_event().await.unwrap();
                    let event=&frame["payload"]["payload"]["event"];
                    if event["type"]=="block_closed" && event["payload"]["block_id"]==bid {break}
                }
                let v=c.call("session.list_blocks",json!({"session_id":sid})).await.unwrap();
                assert!(v["blocks"].as_array().unwrap().iter().all(|b|b["block_id"]!=bid));
            }
        }
        server.finish().await
    }).await.unwrap();
}

#[tokio::test]
async fn explicit_close_updates_the_view_before_retiring_the_block_without_a_child_exit() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (sid,wid,bid)=create(&mut c).await;
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        c.call("block.close",json!({"session_id":sid,"block_id":bid})).await.unwrap();
        // A later child exit, on the same observer, is an ordered boundary.
        let next=c.call("session.new_window",json!({"session_id":sid,
            "layout":{"block":{"flavor":SHELL,"options":{"shell":"none","command":["/bin/sh","-c","exit 0"]}}}})).await.unwrap();
        let mut events=Vec::new();
        loop{
            let frame=c.next_event().await.unwrap();
            let event=&frame["payload"]["payload"]["event"];
            let p=&event["payload"];
            if p["name"]=="child_exited"{
                assert_eq!(p["block_id"],next["block_ids"][0]);
                break
            }
            if p["window_id"]==wid||p["block_id"]==bid {
                events.push(event["type"].as_str().unwrap().to_owned());
            }
        }
        assert_eq!(events,["window_closed","block_closed"]);
        server.finish().await
    }).await.unwrap()
}

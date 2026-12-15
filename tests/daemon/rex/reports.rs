use super::*;

#[tokio::test]
async fn reports_are_scoped_to_the_live_block_and_reset_disposes_status() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid,_,first) = create(&mut c).await;
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        let mut leaf=cat();
        leaf["block"]["options"]["command"]=json!(["/bin/sh","-c",r#"read line; printf '\033]7501;state=working:progress=64\007\033]52;c;Y29weQ==\007'; exec /bin/cat"#]);
        let new=c.call("session.new_window",json!({"session_id":sid,"layout":leaf})).await.unwrap();
        let b=new["block_ids"][0].as_str().unwrap();
        term(&mut c,&sid,b,"write",json!({"data":"start\n"})).await;
        loop {
            let event=c.next_event().await.unwrap();
            let e=&event["payload"]["payload"]["event"]["payload"];
            if e["name"]=="clipboard_written"{
                assert_eq!(e["block_id"],b);
                assert_eq!(e["payload"]["text"],"copy");
                break
            }
        }
        assert_eq!(term(&mut c,&sid,b,"clipboard_read",json!({"offset":1,"max_bytes":2})).await["data"],"op");
        let wrong=c.call(&format!("{CREATOR}.clipboard_read"),json!({"session_id":sid,"block_id":first})).await.unwrap_err();
        assert_eq!(wrong.status,404);
        assert_eq!(term(&mut c,&sid,b,"program_status",json!({})).await["records"][0]["progress"],64);
        term(&mut c,&sid,b,"reset",json!({})).await;
        for m in ["program_status","program_resume_records"]{
            assert_eq!(term(&mut c,&sid,b,m,json!({})).await["records"],json!([]));
        }
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn inspecting_a_terminal_and_a_transfer_block_exposes_their_different_file_contracts() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, bid) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let created = c
            .call(
                "session.new_block",
                json!({"session_id":sid,"flavor":rex::copy::FLAVOR,
            "options":{"working_dir":dir.path()}}),
            )
            .await
            .unwrap();
        let inspect = |block: Value| json!({"session_id":sid,"block_id":block});
        let shell = c
            .call("session.describe_block", inspect(json!(bid)))
            .await
            .unwrap();
        let fs = c
            .call(
                "session.describe_block",
                inspect(created["block_id"].clone()),
            )
            .await
            .unwrap();
        let shell = &shell["api"]["methods"];
        let fs = &fs["api"]["methods"];
        assert_eq!(
            shell["download_begin"]["output_schema"]["properties"]["not_modified"]["type"],
            "boolean"
        );
        assert_eq!(
            fs["download_begin"]["output_schema"]["properties"]["entries"]["type"],
            "integer"
        );
        assert_eq!(
            shell["upload_begin"]["input_schema"]["properties"]["batch"]["type"],
            "string"
        );
        assert!(fs.get("write").is_none());
        assert_eq!(
            fs["upload_begin"]["output_schema"]["properties"]["path"]["type"],
            "string"
        );
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn subscribed_client_gets_live_title_directory_and_resizer_details() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let mut layout = cat();
        layout["block"]["options"]["command"]=json!(["/bin/sh","-c",
            r#"read line; printf '\033]0;Work\007\033]7;file:///tmp\007\007\033]9;4;1;60\007\033]777;notify;Build;Ok\007'; read line"#]);
        let session = c.call("session.create",json!({"initial_windows":[{"layout":layout}]})).await.unwrap();
        let sid=session["session_id"].as_str().unwrap();
        let bid=session["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        let attached=c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        assert_eq!(term(&mut c,sid,bid,"pwd",json!({})).await,json!({}));
        term(&mut c,sid,bid,"resize",json!({"columns":99,"rows":23})).await;
        term(&mut c,sid,bid,"write",json!({"data":"start\n"})).await;
        let mut seen=std::collections::HashMap::new();
        while seen.len()<6 {
            let frame = c.next_event().await.unwrap();
            let e=&frame["payload"]["payload"]["event"]["payload"];
            if e["block_id"]==bid && let Some(name)=e["name"].as_str()
              && matches!(name,"size_changed"|"title_changed"|"pwd_changed"|"bell"|"progress_report"|"desktop_notification") {
                seen.insert(name.to_owned(),e["payload"].clone());
            }
        }
        let size=&seen["size_changed"];
        assert_eq!(size["owner"], attached["client_id"]);
        assert_eq!(size["principal"]["transport"],"unix");
        assert_eq!(size["columns"],99);
        assert_eq!(seen["title_changed"]["title"],"Work");
        assert!(seen["title_changed"]["owner"]["pid"].as_u64().unwrap()>0);
        assert_eq!(seen["title_changed"],term(&mut c,sid,bid,"title",json!({})).await);
        assert_eq!(seen["pwd_changed"]["pwd"],"file:///tmp");
        assert_eq!(seen["pwd_changed"],term(&mut c,sid,bid,"pwd",json!({})).await);
        assert_eq!(seen["bell"],json!({}));
        assert_eq!(seen["progress_report"],json!({"state":"set","progress":60}));
        assert_eq!(seen["desktop_notification"],json!({"title":"Build","body":"Ok"}));
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn workspace_progress_clears_without_changing_focus_or_layout_revision() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let mut layout = cat();
        layout["block"]["options"]["command"]=json!(["/bin/sh","-c",
            r#"read line; printf '\033]9;4;1;33\007'; read line; printf '\033]9;4;0\007'; read line"#]);
        let session = c.call("session.create",json!({"initial_windows":[{"layout":layout}]})).await.unwrap();
        let sid=session["session_id"].as_str().unwrap();
        let bid=session["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        let (tx, mut events)=Connect{endpoints:vec![server.endpoint.clone()],preferred:None,pin:None,autostart:false}.start();
        let Some(Update::State(initial))=events.recv().await else {panic!("no initial view")};
        for expected in ["Working 33%", ""] {
            tx.input(sid,bid,"go\n").unwrap();
            loop {
                let Some(Update::State(next))=events.recv().await else {panic!("workspace disconnected")};
                if next.activity == expected {
                    assert_eq!(initial.identity,next.identity);
                    assert_eq!(initial.revision,next.revision);
                    assert_eq!(initial.focused(),next.focused());
                    break;
                }
            }
        }
        drop(tx);
        server.finish().await;
    }).await.unwrap();
}

async fn report(c: &mut Control, bid: &str, name: &str) -> Value {
    loop {
        let message = c.next_event().await.unwrap();
        let body = &message["payload"]["payload"]["event"]["payload"];
        if body["name"] == name && body["block_id"] == bid {
            return body["payload"].clone();
        }
    }
}

#[tokio::test]
async fn clients_select_independently_and_a_hyperlink_click_only_reports_its_target() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let mut second=server.control().await;
        let (sid,_,_)=create(&mut c).await;
        for cl in [&mut c,&mut second] {
            cl.call("session.attach",json!({"session_id":sid})).await.unwrap();
        }
        let mut layout=cat();
        layout["block"]["options"]["command"]=json!(["/bin/sh","-c",r#"printf 'left right \033]8;;https://example.org\007link\033]8;;\007\033]2;ready\007'; exec /bin/cat"#]);
        let win=c.call("session.new_window",json!({"session_id":sid,"layout":layout})).await.unwrap();
        let b=win["block_ids"][0].as_str().unwrap();
        loop {
            if term(&mut c,&sid,b,"title",json!({})).await["title"]=="ready" {break;}
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let event=|action:&str,x:u16|json!({"session_id":sid,"block_id":b,"event":{"type":"mouse","payload":{"action":action,"button":"left","x":x,"y":0}}});
        c.call("block.event",event("press",0)).await.unwrap();
        second.call("block.event",event("press",5)).await.unwrap();
        c.call("block.event",event("motion",3)).await.unwrap();
        c.call("block.event",event("release",3)).await.unwrap();
        second.call("block.event",event("release",9)).await.unwrap();
        assert_eq!(report(&mut c,b,"selection_copied").await,json!({"text":"left","bytes":4}));
        assert_eq!(report(&mut c,b,"selection_copied").await,json!({"text":"right","bytes":5}));
        for action in ["press","release"] { c.call("block.event",event(action,12)).await.unwrap(); }
        assert_eq!(report(&mut c,b,"url_clicked").await,json!({"url":"https://example.org"}));
        let forged=json!({"session_id":sid,"block_id":b,"event":{"type":"url_clicked","payload":{"url":"file:///tmp"}}});
        assert_eq!(c.call("block.event",forged).await.unwrap_err().status,400);
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn process_notifications_track_a_directory_change_and_repeat_on_stream_start() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let mut other = server.control().await;
        let (sid, _, _) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        other
            .call("session.attach_all", json!({"event_scope":"all"}))
            .await
            .unwrap();
        let mut leaf = cat();
        std::fs::create_dir(dir.path().join("next")).unwrap();
        leaf["block"]["options"]["cwd"] = json!(dir.path());
        leaf["block"]["options"]["command"] =
            json!(["/bin/sh", "-c", "read line; cd next; read line"]);
        let win = c
            .call(
                "session.new_window",
                json!({"session_id":sid,"layout":leaf,"focus":true}),
            )
            .await
            .unwrap();
        let bid = win["block_ids"][0].as_str().unwrap();
        let pending = report(&mut other, bid, "process_changed").await;
        assert_eq!(pending, json!({"generation":1,"foreground":null}));
        let running = report(&mut other, bid, "process_changed").await;
        assert_eq!(running["generation"], 2);
        let cwd = running["foreground"]["cwd"].as_str().unwrap();
        assert_eq!(
            Path::new(cwd).canonicalize().unwrap(),
            dir.path().canonicalize().unwrap()
        );
        term(&mut c, &sid, bid, "write", json!({"data":"go\n"})).await;
        let moved = report(&mut other, bid, "process_changed").await;
        assert_eq!(moved["generation"], 3);
        assert_eq!(moved["foreground"]["pid"], running["foreground"]["pid"]);
        assert!(
            moved["foreground"]["cwd"]
                .as_str()
                .unwrap()
                .ends_with("/next")
        );
        let ticket = c.ticket(&sid, bid, "terminal").await.unwrap();
        let mut data = Data::connect(&server.endpoint, &ticket, LIMIT)
            .await
            .unwrap();
        bytes_until(&mut data, b"\"type\":\"resize\"").await;
        let active = report(&mut other, bid, "process_changed").await;
        assert_eq!(active["generation"], 4);
        assert_eq!(active["foreground"], moved["foreground"]);
        data.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test]
async fn ports_changed_tracks_a_local_terminal_listener_and_is_cleared_at_exit() {
    if !Path::new("/usr/bin/perl").exists()
        || !["/usr/sbin/lsof", "/usr/bin/lsof"]
            .iter()
            .any(|tool| Path::new(tool).exists())
    {
        return;
    }
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (sid,_,_)=create(&mut c).await;
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        let mut leaf=cat();
        // Ephemeral loopback only. No connection is made or accepted.
        leaf["block"]["options"]["command"]=json!(["/usr/bin/perl","-MIO::Socket::INET","-e",
            r#"alarm 2; my $s=IO::Socket::INET->new(LocalAddr=>"127.0.0.1",LocalPort=>0,Listen=>1) or die; $|=1; print $s->sockport; scalar <STDIN>;"#]);
        let win=c.call("session.new_window",json!({"session_id":sid,"layout":leaf})).await.unwrap();
        let bid=win["block_ids"][0].as_str().unwrap();
        let listening=report(&mut c,bid,"ports_changed").await;
        let port=&listening["ports"][0];
        assert_eq!(port["address"],"127.0.0.1");
        let text=term(&mut c,&sid,bid,"format",json!({})).await;
        assert_eq!(text["content"],port["port"].to_string());
        let view=term(&mut c,&sid,bid,"ports",json!({})).await;
        assert_eq!(view,listening);
        term(&mut c,&sid,bid,"write",json!({"data":"\n"})).await;
        let closed=report(&mut c,bid,"ports_changed").await;
        assert_eq!(closed,json!({"status":"ok","ports":[],"processes":[]}));
        server.finish().await;
    }).await.unwrap();
}

use super::*;

#[tokio::test]
async fn terminal_uploads_acknowledge_exact_sizes_and_paste_paths_in_batch_order() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (sid,_,bid)=create(&mut c).await;
        c.call("session.attach",json!({"session_id":sid})).await.unwrap();
        let reference=||format!("upload:{}",uuid::Uuid::new_v4());
        for (index,name,body) in [(1,"second",b"AB".as_slice()),(0,"../first file",b"CD")]{
            let args=json!({"ref":reference(),"name":name,"size":2,"batch":"two","index":index,"count":2});
            let r=term(&mut c,&sid,&bid,"upload_begin",args).await;
            let ticket=r["ticket"].as_str().unwrap();
            let mut stream=Data::connect_bytes(&server.endpoint,ticket,LIMIT).await.unwrap();
            assert!(stream.next_chunk().await.unwrap().unwrap().is_empty());
            stream.send_chunk(body.into()).await.unwrap();
            stream.send_chunk(Default::default()).await.unwrap();
            assert!(stream.next_chunk().await.unwrap().is_none());
            assert!(Data::connect_bytes(&server.endpoint,ticket,LIMIT).await.is_err());
            if index==1{
                let content=term(&mut c,&sid,&bid,"format",json!({"format":"text","trim":true})).await;
                assert!(!content["content"].as_str().unwrap().contains("second"));
            }
        }
        loop{
            let content=term(&mut c,&sid,&bid,"format",json!({"format":"text","trim":true})).await;
            let text=content["content"].as_str().unwrap().replace('\n',"");
            if let Some(end)=text.find("second"){
                assert!(text.find("first file").unwrap()<end);
                break;
            }
            tokio::task::yield_now().await;
        }
        let r=term(&mut c,&sid,&bid,"upload_begin",json!({"ref":reference(),"name":"short","size":100})).await;
        let mut stream=Data::connect_bytes(&server.endpoint,r["ticket"].as_str().unwrap(),LIMIT).await.unwrap();
        assert!(stream.next_chunk().await.unwrap().unwrap().is_empty());
        stream.send_chunk(Default::default()).await.unwrap();
        assert!(stream.next_chunk().await.is_err());
        let root=dir.path().join("state/rex/uploads");
        let mut files=Vec::new();
        for entry in std::fs::read_dir(root).unwrap(){
            for f in std::fs::read_dir(entry.unwrap().path()).unwrap(){files.push(f.unwrap().path())}
        }
        assert_eq!(files.len(),2);
        let file=files.iter().find(|p|p.ends_with("first file")).unwrap();
        let download=||json!({"ref":format!("download:{}",uuid::Uuid::new_v4()),"path":file});
        let r=term(&mut c,&sid,&bid,"download_begin",download()).await;
        let mut stream=Data::connect_bytes(&server.endpoint,r["ticket"].as_str().unwrap(),LIMIT).await.unwrap();
        stream.send_chunk(Default::default()).await.unwrap();
        assert_eq!(stream.next_chunk().await.unwrap().unwrap(),&b"CD"[..]);
        assert!(stream.next_chunk().await.unwrap().unwrap().is_empty());
        assert!(stream.next_chunk().await.unwrap().is_none());
        let mut opts=download();opts["if_none_match"]=r["version"].clone();
        let unchanged=term(&mut c,&sid,&bid,"download_begin",opts).await;
        assert_eq!(unchanged["not_modified"],true);
        assert!(unchanged.get("ticket").is_none());
        c.close().await;server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn clipboard_image_upload_preserves_bytes_and_inserts_a_path() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use mpx::rex::workspace::Upload;

    timeout(LIMIT, async {
        let uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a5z8AAAAASUVORK5CYII=";
        let bytes = STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
        let upload = Upload::clipboard_image(uri).unwrap();
        assert_eq!(upload.files().collect::<Vec<_>>(), [("clipboard.png", bytes.len() as u64)]);
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, block) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid})).await.unwrap();
        let (tx, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            preferred: Some(sid.clone()),
            pin: None,
            autostart: false,
        }.start();
        assert!(matches!(updates.recv().await, Some(Update::State(_))));
        let uploads = dir.path().join("state/rex/uploads");
        assert!(!uploads.exists());
        upload.send(tx.clone(), sid.clone(), block.clone()).await.unwrap();
        let folder = std::fs::read_dir(uploads).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read(folder.join("clipboard.png")).unwrap(), bytes);
        loop {
            let output = term(&mut c, &sid, &block, "format", json!({"trim":true})).await;
            if output["content"].as_str().unwrap().replace('\n', "").contains("clipboard.png'") {
                break;
            }
            tokio::task::yield_now().await;
        }
        drop(tx);
        drop(updates);
        c.close().await;
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn finder_drops_report_existing_access_in_order_without_exposing_tokens() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let method = "server.apple.grant_file_access";
        let help = c.call("help.all", json!({})).await.unwrap();
        let methods = help["methods"].as_array().unwrap();
        let check = methods.iter().find(|m| m["name"] == method).unwrap();
        assert_eq!(check["local"], true);
        assert_eq!(
            check["input_schema"]["properties"]["files"]["items"]["required"],
            json!(["path"])
        );
        assert_eq!(
            c.call("server.apple.privacy_status", json!({}))
                .await
                .unwrap(),
            json!({"services":[]})
        );
        assert_eq!(
            c.call(method, json!({"files":null})).await.unwrap(),
            json!({"files":[]})
        );
        let file = dir.path().join("plain");
        std::fs::write(&file, b"original").unwrap();
        let missing = dir.path().join("absent");
        let mut files = vec![
            json!({"path":file,"token":"private-input"}),
            json!({"path":dir.path()}),
            json!({"path":missing}),
            json!({"path":"relative"}),
            json!({"path":missing,"token":"private-input"}),
        ];
        let result = c.call(method, json!({"files":files})).await.unwrap();
        assert!(!result.to_string().contains("private-input"));
        for (i, (response, request)) in result["files"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&files)
            .enumerate()
        {
            assert_eq!(response["path"], request["path"]);
            assert_eq!(
                response["access"],
                if i < 2 { "readable" } else { "denied" }
            );
        }
        assert_eq!(result["files"].as_array().unwrap().len(), files.len());
        assert!(!missing.exists());
        assert_eq!(std::fs::read(file).unwrap(), b"original");
        files.resize(257, json!({}));
        for bad in [
            json!(files),
            json!([{"token":123}]),
            json!([{"path":1}]),
            json!({}),
        ] {
            assert_eq!(
                c.call(method, json!({"files":bad})).await.unwrap_err().code,
                "bad_request"
            );
        }
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn disabling_file_transfers_removes_the_creator_and_refuses_terminal_tickets() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::configured(dir.path(), false, Default::default(), true).await;
        let mut c = server.control().await;
        let check = "server.apple.grant_file_access";
        let help = c.call("help.all", json!({})).await.unwrap();
        assert!(!help["methods"].to_string().contains(check));
        assert!(
            c.call(check, json!({"files":[{"path":dir.path()}]}))
                .await
                .is_err()
        );
        let (sid, _, bid) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let creators = c.call("block_creator.list", json!({})).await.unwrap();
        assert!(!creators.to_string().contains(rex::copy::CREATOR));
        let actions = c.call("client.keymap", json!({})).await.unwrap();
        assert!(!actions["actions"].to_string().contains("upload_begin"));
        let info = c
            .call(
                "session.describe_block",
                json!({"session_id":sid,"block_id":bid}),
            )
            .await
            .unwrap();
        assert!(info["api"]["methods"].get("upload_begin").is_none());
        assert!(
            c.call(
                "session.new_block",
                json!({"session_id":sid,"flavor":rex::copy::FLAVOR})
            )
            .await
            .is_err()
        );
        let req = json!({"session_id":sid,"block_id":bid,"method":"upload_begin","args":{
            "ref":format!("upload:{}",uuid::Uuid::new_v4()),"name":"x","size":1}});
        assert_eq!(
            c.call("block.method", req).await.unwrap_err().code,
            "not_found"
        );
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn directory_picker_resolves_home_preserves_links_and_reports_invalid_locations() {
    timeout(LIMIT, async {
        let dir = temp();
        let root = dir.path();
        let parent = root.join("project");
        std::fs::create_dir_all(parent.join("Apple")).unwrap();
        std::fs::create_dir_all(parent.join("Apricot")).unwrap();
        std::fs::write(parent.join("x.txt"), "hello").unwrap();
        std::os::unix::fs::symlink("Apple", parent.join("link")).unwrap();
        std::os::unix::fs::symlink("x.txt", parent.join("alias")).unwrap();
        std::os::unix::fs::symlink("gone", parent.join("dangling")).unwrap();
        let server = Server::start(root, false).await;
        let mut c = server.control().await;
        let (s, _, b) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":s}))
            .await
            .unwrap();
        let process = term(&mut c, &s, &b, "process", json!({})).await;
        assert_eq!(process["home"], json!(root));
        assert_eq!(process["foreground"]["pid"], process["child"]["pid"]);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert!(process["child"]["path"].as_str().unwrap().ends_with("/cat"));
        let ports = term(&mut c, &s, &b, "ports", json!({})).await;
        assert_eq!(ports["ports"], json!([]));
        assert_eq!(ports["processes"], json!([]));
        assert!(matches!(
            ports["status"].as_str(),
            Some("ok" | "partial" | "unsupported")
        ));
        let request = json!({"path":"~/project","prefix":"ap","limit":1});
        let subset = term(&mut c, &s, &b, "list_dir", request).await;
        assert_eq!(subset["entries"].as_array().unwrap().len(), 1);
        assert_eq!(subset["truncated"], true);
        let request = json!({"path":"~/project","files":true,"limit":0});
        let v = term(&mut c, &s, &b, "list_dir", request).await;
        assert_eq!(v["status"], "ok");
        assert_eq!(v["path"], json!(parent));
        assert_eq!(v["home"], json!(root));
        let entries = v["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 5);
        assert!(entries.contains(&json!({"name":"alias","file":true,"symlink":true})));
        assert!(entries.contains(&json!({"name":"link","symlink":true})));
        for (path, status) in [("link", "ok"), ("missing", "missing"), ("x.txt", "not_dir")] {
            let request = json!({"path":format!("~/project/{path}")});
            let answer = term(&mut c, &s, &b, "list_dir", request).await;
            assert_eq!(answer["status"], status);
            assert_eq!(answer["entries"], json!([]));
            assert_eq!(answer["path"], json!(parent.join(path)));
        }
        server.finish().await;
    })
    .await
    .unwrap();
}

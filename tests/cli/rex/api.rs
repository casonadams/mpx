use super::*;

#[tokio::test]
async fn config_check_only_discovers_mpx_scripts() {
    timeout(LIMIT, async {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let own = root.join("mpx/init.lua");
        let unrelated = root.join("rex/init.lua");
        for file in [&own, &unrelated] {
            std::fs::create_dir(file.parent().unwrap()).unwrap();
        }
        std::fs::write(&unrelated, "rex.bind('ctrl+g','pane.zoom')").unwrap();
        let check = || {
            let mut cmd =
                Fixture::command_at(root, "unix:///unused", &["config", "check", "--json"]);
            cmd.env("MPX_CONFIG", root.join("rex/config.toml"));
            cmd
        };
        let report = |out: std::process::Output| -> Value {
            assert!(out.status.success(), "{out:?}");
            serde_json::from_slice(&out.stdout).unwrap()
        };
        let missing = report(check().output().await.unwrap());
        assert_eq!(missing["path"], own.to_str().unwrap());
        assert_eq!(missing["exists"], false);
        assert_eq!(missing["bindings"], 0);

        std::fs::write(
            &own,
            "rex.action{name='local_theme', title='Local theme', run=function() end}",
        )
        .unwrap();
        let found = report(
            check()
                .env("REX_CONFIG", &unrelated)
                .output()
                .await
                .unwrap(),
        );
        assert_eq!(found["path"], own.to_str().unwrap());
        assert_eq!(found["actions"][0]["name"], "local_theme");
        assert_eq!(found["bindings"], 0);
        let explicit = report(
            check()
                .arg("--config")
                .arg(&unrelated)
                .output()
                .await
                .unwrap(),
        );
        assert_eq!(explicit["bindings"], 1);
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn event_followers_and_stdio_clients_and_chunked_output_see_the_same_pane() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let new = fx.create_session().await;
        let bid = new["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        let mut follower = fx
            .command(&["events", "--all", "--json", "-s", "project"])
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(follower.stdout.take().unwrap()).lines();
        let event = lines.next_line().await.unwrap().unwrap();
        assert!(event.contains("client_connected"), "{event}");
        let mut raw = fx
            .command(&["__internal", "dial-stdio"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = raw.stdin.take().unwrap();
        input
            .write_all(b"GET /api/help HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        // Leave stdin open. Remote EOF alone must end a dial-stdio process.
        let output = raw.wait_with_output().await.unwrap();
        drop(input);
        assert!(String::from_utf8_lossy(&output.stdout).contains("session.bootstrap"));
        fx.run(&["send", "-b", bid, "command"], 0).await;
        fx.run(&["send-key", "-b", bid, "enter"], 0).await;
        loop {
            let out = fx.run(&["capture", "--trim", "-b", bid], 0).await;
            if out.matches("command").count() >= 2 {
                break;
            }
        }
        let result = fx
            .json(&["block", "call", "-b", bid, "format", r#"{"max_bytes":3}"#])
            .await;
        assert_eq!(result["content"], "com");
        let block = fx
            .json(&["api", "call", "-s", "project", "session.list_blocks"])
            .await;
        assert_eq!(block["blocks"][0]["block_id"], bid);
        let mut data = fx.command(&["block", "stream", bid]).spawn().unwrap();
        let mut seen = data.stdout.take().unwrap();
        // The default Rex stream starts with the binary terminal snapshot.
        let mut bytes = Vec::new();
        while !bytes.windows(7).any(|s| s == b"command") {
            assert_ne!(seen.read_buf(&mut bytes).await.unwrap(), 0);
        }
        assert!(bytes.starts_with(b"GHOSTSNP\x01\x00"));
        fx.run(&["send", "-b", bid, "again\r"], 0).await;
        while !bytes.windows(5).any(|s| s == b"again") {
            assert_ne!(seen.read_buf(&mut bytes).await.unwrap(), 0);
        }
        fx.run(&["block", "close", "-s", "project", bid], 0).await;
        assert!(
            data.wait().await.unwrap().success(),
            "closing a block ends its stream"
        );
        follower.kill().await.unwrap();
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn api_discovery_and_error_codes_are_scriptable() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let summary = fx.run(&["server", "status"], 0).await;
        assert!(
            summary.contains(&fx.ep)
                && summary.contains("revision 31")
                && summary.contains("peer_credentials")
        );
        let status = fx.json(&["server", "status", "--json"]).await;
        assert_eq!(status["endpoint"], fx.ep);
        assert_eq!(
            fx.json(&["version", "--json"]).await["api_revision"],
            rex::REVISION
        );
        assert!(fx.run(&["--help"], 0).await.contains("window"));
        assert!(
            fx.run(&["__internal", "future-hook", "--new-flag"], 0)
                .await
                .is_empty()
        );
        assert!(
            fx.run(&["__internal", "--help"], 0)
                .await
                .contains("session-start")
        );
        let method = fx
            .json(&["api", "describe", "session.new_split", "--json"])
            .await;
        let schema = &method["input_schema"];
        assert_eq!(method["name"], "session.new_split");
        assert_eq!(
            schema["required"],
            serde_json::json!(["session_id", "direction", "side", "layout"])
        );
        assert_eq!(schema["properties"]["focus"]["type"], "boolean");
        assert_eq!(schema["properties"]["ratio"]["exclusiveMinimum"], 0);
        fx.run(&["api", "describe", "session.unknown"], 3).await;
        let api = fx.json(&["api", "list", "--json"]).await;
        assert_eq!(api["http"]["data_path"], "/api/data");
        let methods = fx.run(&["api", "ls", "-q"], 0).await;
        assert!(methods.lines().is_sorted());
        assert!(
            methods
                .lines()
                .any(|m| m == "com.superlogical.terminal.process")
        );
        let description = fx
            .run(&["api", "describe", "com.superlogical.terminal.process"], 0)
            .await;
        assert!(description.contains("Method: com.superlogical.terminal.process"));
        assert!(description.contains("Input schema:"));
        fx.run(&["api", "call", "session.view", "[]"], 2).await;
        fx.run(&["kill", "gone"], 3).await;
        fx.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn do_runs_inline_layouts_terminal_actions_local_commands_and_timers() {
    timeout(LIMIT,async{
        let f=Fixture::start().await;
        let new=f.create_session().await;
        let sid=new["session_id"].as_str().unwrap();
        let bid=new["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        let r=f.json(&["do","-s",sid,"-b",bid,"com.superlogical.terminal.write","data=hello","--json"]).await;
        assert_eq!(r["bytes_written"],5);
        let r=f.json(&["do","-s",sid,"-b",bid,"-e",r#"
            local a=rex.layout.block{flavor="com.superlogical.terminal.shell",options={shell="none",command={"cat"}}}
            local w=assert(rex.session.new_window{layout=rex.layout.horizontal(.5,a,a)})
            local size=assert(rex.block():size())
            local r=assert(rex.exec({"/bin/echo",rex.args.greeting},{timeout=1}))
            return {width=size.columns, blocks=#w.block_ids, msg=r.stdout}
        "#,"greeting=hello","--json"]).await;
        assert_eq!(r,serde_json::json!({"width":80,"blocks":2,"msg":"hello\n"}));
        f.run(&["do","-s",sid,"-e","rex.after(.002,function() rex.stop(17) end)","--for=100ms"],17).await;
        let result=f.json(&["actions","--json"]).await;
        assert!(result["actions"].as_array().unwrap().iter().any(|v|v["name"]=="com.superlogical.terminal.reset"));
        let file=f.dir.path().join("init.lua");
        std::fs::write(&file,"rex.bind('ctrl+g','pane.zoom')").unwrap();
        let cfg=f.json(&["config","check","--config",file.to_str().unwrap(),"--json"]).await;
        assert_eq!(cfg["bindings"],1);
        assert_eq!(cfg["exists"],true);
        assert_eq!(cfg["resume_rules"].as_array().unwrap().len(),8);
        assert_eq!(f.json(&["config","reload","--json"]).await["generation"],2);
        assert_eq!(f.json(&["keymap","--json"]).await["bindings"][0]["action"],"pane.zoom");
        f.close().await
    }).await.unwrap()
}

#[tokio::test]
async fn lua_wait_filters_events_and_handlers_receive_the_same_block_by_both_names() {
    timeout(LIMIT,async{
        let f=Fixture::start().await;
        let session=f.create_session().await;
        let sid=session["session_id"].as_str().unwrap();
        let first=session["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        let script=r#"
            assert(rex.session.set_label{label="work"})
            local ev,ctx=rex.wait("session_label_changed",{label="work"},.35)
            assert(ev and ev.label=="work" and ev.payload.label=="work")
            local other,err=rex.wait("session_label_changed",.002)
            assert(not other and err=="timeout", tostring(err))
            return {session=ctx.session_id,origin=ctx.origin}
        "#;
        assert_eq!(f.json(&["do","-s",sid,"-b",first,"-e",script,"--json"]).await,
            serde_json::json!({"session":sid,"origin":"event"}));
        let script=r#"
            local flags={}
            local check=function(ctx,ev)
                assert(ev.type=="block_event" and ev.name=="title_changed")
                assert(ev.title=="Ready" and ev.payload.title=="Ready")
                assert(ev.block_id==ctx.block_id and ev.creator_name=="com.superlogical.terminal")
                if flags.full and flags.all then rex.stop(19) end
            end
            rex.on("terminal.title_changed",function(ctx,ev)flags.full=true;check(ctx,ev)end)
            rex.on("block_event",function(ctx,ev)
                if ev.name=="title_changed" then flags.all=true; check(ctx,ev) end
            end)
            local a=rex.layout.block{flavor="com.superlogical.terminal.shell",
                options={shell="none",command={"/bin/sh","-c","printf '\\033]2;Ready\\007'; exec /bin/cat"}}}
            assert(rex.session.new_window{layout=a})
        "#;
        f.run(&["do","-s",sid,"-b",first,"-e",script,"--for=500ms","--fail-fast"],19).await;
        f.close().await
    }).await.unwrap()
}

#[tokio::test]
async fn scripts_can_tell_argument_errors_from_server_rejections_and_missing_targets() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        f.create_session().await;
        f.run(&["api", "call", "block.close", "[]"], 2).await;
        f.run(&["api", "call", "block.close", "{}"], 1).await;
        f.run(&["api", "call", "missing.method"], 3).await;
        f.run(&["block", "call", "-s", "project", "missing"], 1)
            .await;
        f.run(&["do", "undefined"], 1).await;
        f.run(&["session", "inspect", "missing"], 3).await;
        f.run(&["session", "inspect", "-s", "missing"], 2).await;
        f.run(&["split", "-s", "project", "--direction=bad"], 2)
            .await;
        assert_eq!(
            f.run(&["block", "ls", "-A", "-q", "-s", "missing"], 0)
                .await
                .lines()
                .count(),
            1
        );
        f.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn raw_api_session_id_attaches_the_requested_session_and_checks_conflicting_targets() {
    let check = async {
        let fx = Fixture::start().await;
        let session = fx.create_session().await;
        let sid = &session["session_id"];
        let request = serde_json::json!({"session_id":sid}).to_string();
        let view = fx.json(&["api", "call", "session.view", &request]).await;
        assert_eq!(&view["session_id"], sid);
        assert_eq!(view["windows"][0]["label"], "main");
        let absent = r#"{"session_id":"session:00000000-0000-0000-0000-000000000000"}"#;
        fx.run(&["api", "call", "session.view", absent], 3).await;
        fx.run(&["api", "call", "session.view", "-s", "project", absent], 2)
            .await;
        for invalid in [
            r#"{"session_id":1}"#,
            r#"{"session_id":"wrong"}"#,
            r#"{"session_id":null}"#,
        ] {
            fx.run(&["api", "call", "session.attach", invalid], 2).await;
        }
        fx.close().await;
    };
    timeout(LIMIT, check).await.unwrap();
}

#[tokio::test]
async fn invalid_terminal_arguments_fail_before_dialing_or_sending_a_valid_prefix() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let missing = format!("unix://{}/missing", f.dir.path().display());
        for (args, message) in [
            (
                &["send-key", "a", "ctrl+key_c"][..],
                "unknown key \"key_c\"",
            ),
            (
                &["block", "send-key", "--action", "tap", "x"],
                "unknown key action \"tap\"",
            ),
            (
                &["block", "capture", "--format=raw"],
                "invalid format \"raw\"",
            ),
        ] {
            let result = f
                .command(&["-S", &missing])
                .args(args)
                .output()
                .await
                .unwrap();
            assert_eq!(result.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&result.stderr).contains(message));
        }
        f.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn block_calls_use_only_the_selected_blocks_methods() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let layout = serde_json::json!({"block":{"flavor":rex::onboarding::FLAVOR,"options":{"step":"hello"}}});
        let args = serde_json::json!({"initial_windows":[{"layout":layout}]}).to_string();
        let made = f.json(&["api","call","session.create",&args]).await;
        let id = made["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        for name in ["server.status", "write", "com.superlogical.onboarding.state"] {
            let result = f.command(&["block","call","-b",id,name]).output().await.unwrap();
            assert_eq!(result.status.code(), Some(1));
            assert!(result.stdout.is_empty());
            let text = String::from_utf8(result.stderr).unwrap();
            assert!(text.contains(&format!("has no method {name:?}; methods: set_step, state")), "{text}");
        }
        let changed = f.json(&["block","call","-b",id,"set_step",r#"{"step":"settings"}"#]).await;
        assert_eq!(changed["step"], "settings");
        let current = f.json(&["block","call","-b",id,"state"]).await;
        assert_eq!(changed, current);
        f.close().await;
    }).await.unwrap();
}

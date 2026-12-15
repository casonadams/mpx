use super::*;

const ID: &str = "host:019a2f7e-5b1c-7d3e-9f40-6a8b2c1d0e57";
const BUILD: &str = r#"rex.host{label="Build",endpoint="ssh://build.invalid",icon="cube",id="host:019a2f7e-5b1c-7d3e-9f40-6a8b2c1d0e57"}"#;
async fn list(c: &mut Control) -> Value {
    c.call("hosts.list", json!({})).await.unwrap()
}

#[tokio::test]
async fn reload_announces_the_merged_directory_and_removing_a_declaration_persists() {
    timeout(LIMIT,async {
        let dir=temp();
        let cfg=dir.path().join("init.lua");
        let server=Server::start(dir.path(),true).await;
        let mut c=server.control().await;
        let mut observer=server.control().await;
        let empty=list(&mut c).await;
        std::fs::write(&cfg,BUILD).unwrap();
        c.call("server.config_reload",json!({})).await.unwrap();
        let built=list(&mut c).await;
        assert_eq!(built["hosts"],json!([{"label":"Build","endpoints":["ssh://build.invalid"],"id":ID,"source":"init.lua:1","icon":"cube"}]));
        assert_eq!(built["hash"],"9dffc4dc1f7077797176b420b16f08278685e23cbb750b0bd792b911752cb3ac");
        loop{
            let frame=observer.next_event().await.unwrap();
            if frame["payload"]["type"]=="hosts_changed"{
                assert_eq!(frame["payload"]["payload"]["hash"],built["hash"]);
                break
            }
        }
        assert_eq!(c.call("hosts.remove",json!({"id":ID})).await.unwrap(),json!({"removed":true,"hash":empty["hash"]}));
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(),BUILD);
        c.close().await;
        observer.close().await;
        server.finish().await;
        let server=Server::start(dir.path(),true).await;
        let mut c=server.control().await;
        assert_eq!(list(&mut c).await,empty);
        let edit=c.call("hosts.put",json!({"host":{"id":ID,"label":"Changed","endpoints":["ssh://other.invalid"]}})).await.unwrap();
        let view=list(&mut c).await;
        assert_eq!(view["hash"],edit["hash"]);
        assert_eq!(view["hosts"],json!([edit["host"]]));
        assert!(view["hosts"][0].get("source").is_none());
        c.close().await;
        server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn invalid_and_duplicate_declarations_are_diagnosed_without_importing_ssh_profiles() {
    timeout(LIMIT, async {
        let dir = temp();
        let cfg = dir.path().join("init.lua");
        let text = format!(
            r#"{BUILD}
rex.host{{label="alpha",endpoints={{"ssh://primary","ssh://secondary"}}}}
rex.host{{label="build",endpoint="ssh://duplicate.invalid"}}
rex.host{{label="invalid",endpoint="ssh://one",endpoints={{"ssh://two"}}}}
rex.host{{label="wrong",icon=5,endpoint="ssh://wrong"}}
rex.host{{label="other",url="ssh://other"}}
rex.host{{label="bad",endpoint="ssh://-f"}}"#
        );
        std::fs::write(&cfg, &text).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let first = list(&mut c).await;
        let initial = &first["hosts"][0];
        assert_eq!(first["hosts"].as_array().unwrap().len(), 2);
        assert_eq!(initial["label"], "alpha");
        assert_eq!(
            initial["endpoints"],
            json!(["ssh://primary", "ssh://secondary"])
        );
        assert_eq!(first["diagnostics"].as_array().unwrap().len(), 5);
        assert_eq!(first["hosts"][1]["id"], ID);
        std::fs::write(
            &cfg,
            text.replace("alpha", "ALPHA").replace("primary", "new"),
        )
        .unwrap();
        let issues = c.call("server.config_reload", json!({})).await.unwrap();
        assert_eq!(issues["diagnostics"].as_array().unwrap().len(), 4);
        let next = list(&mut c).await;
        assert_eq!(next["hosts"][0]["id"], initial["id"]);
        assert_ne!(next["hash"], first["hash"]);
        assert!(!dir.path().join("state/peers/hosts.json").exists());
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn removing_a_stored_host_allows_a_later_lua_declaration_with_the_same_id() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let mut host =
            json!({"id":ID,"label":"Before","endpoints":["ssh://example.invalid"],"other":true});
        for key in ["icon", "added_from", "host_id"] {
            host[key] = json!(5);
            let failure = c.call("hosts.put", json!({"host":host})).await.unwrap_err();
            assert_eq!(failure.status, 400);
            host.as_object_mut().unwrap().remove(key);
        }
        let stored = c.call("hosts.put", json!({"host":host})).await.unwrap();
        assert_eq!(stored["host"]["other"], true);
        c.call("hosts.remove", json!({"id":ID})).await.unwrap();
        std::fs::write(dir.path().join("init.lua"), BUILD).unwrap();
        c.call("server.config_reload", json!({})).await.unwrap();
        let found = list(&mut c).await;
        assert_eq!(found["hosts"][0]["id"], ID);
        assert_eq!(found["hosts"][0]["label"], "Build");
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

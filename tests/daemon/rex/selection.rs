use super::*;

#[tokio::test]
async fn focus_history_and_ordered_block_actions_use_the_focused_pane() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, first, _) = create(&mut c).await;
        c.call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let second = c
            .call(
                "session.new_window",
                json!({"layout":cat(),"focus":true,"session_id":sid}),
            )
            .await
            .unwrap();
        c.call(
            "session.focus_window",
            json!({"session_id":sid,"window_id":first}),
        )
        .await
        .unwrap();
        let r = c
            .call(
                "focus_history.reverse",
                json!({"session_id":sid,"not_window_id":first}),
            )
            .await
            .unwrap();
        assert_eq!(r["block_id"], second["block_ids"][0]);
        assert_eq!(r["reversed"], true);
        let result = c
            .call(
                "client.action",
                json!({"session_id":sid,"action":format!("{CREATOR}.size")}),
            )
            .await
            .unwrap();
        assert_eq!(result["result"]["owner"], c.welcome["client"]["id"]);
        assert!(!result["ordered_after"].as_str().unwrap().is_empty());
        assert_eq!(
            c.call("focus_history.reverse", json!({"cursor":r["cursor"]}))
                .await
                .unwrap()["reversed"],
            false
        );
        let action = format!("{CREATOR}.reset");
        assert_eq!(
            c.call(
                "client.action",
                json!({"session_id":sid,"action":action,"args":{}})
            )
            .await
            .unwrap_err()
            .status,
            400
        );
        let keymap = c.call("client.keymap", json!({})).await.unwrap();
        assert!(
            keymap["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == action && a.get("args").is_none())
        );
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn shared_zoom_targets_the_window_or_selects_the_block_and_survives_tab_switches() {
    timeout(LIMIT, async {
        let dir=temp();
        let server=Server::start(dir.path(), false).await;
        let mut c=server.control().await;
        let (sid,wid,left)=create(&mut c).await;
        let session=json!({"session_id":sid});
        c.call("session.attach",session.clone()).await.unwrap();
        let split=c.call("session.new_split",json!({"session_id":sid,"anchor_id":left,"direction":"horizontal","side":"after","layout":cat(),"focus":true})).await.unwrap();
        let right=&split["block_ids"][0];
        let second=c.call("session.new_window",json!({"session_id":sid,"layout":cat(),"focus":false})).await.unwrap();
        let other=&second["window_id"];
        let next=&second["block_ids"][0];
        let inactive=c.call("session.zoom_block",json!({"session_id":sid,"window_id":other,"zoom":null})).await.unwrap();
        assert_eq!(inactive["block_id"],*next);
        assert_eq!(inactive["zoomed"],true);
        let focus=c.call("session.view",session.clone()).await.unwrap();
        assert_eq!(focus["active_window_id"],wid);
        assert_eq!(focus["windows"][1]["zoomed_block_id"],*next);
        let both=c.call("session.zoom_block",json!({"session_id":sid,"window_id":wid,"block_id":right})).await.unwrap_err();
        assert_eq!(both.status,400);
        let zoom=c.call("session.zoom_block",session.clone()).await.unwrap();
        assert_eq!(zoom["block_id"],*right);
        assert_eq!(zoom["zoomed"],true);
        for tab in [other,&json!(wid)] {
            c.call("session.focus_window",json!({"session_id":sid,"window_id":tab})).await.unwrap();
        }
        c.call("session.focus_block",json!({"session_id":sid,"block_id":right})).await.unwrap();
        let focus=c.call("session.view",session.clone()).await.unwrap();
        assert_eq!(focus["windows"][0]["zoomed_block_id"],*right);
        assert_eq!(focus["windows"][1]["zoomed_block_id"],*next);
        let swap=c.call("session.zoom_block",json!({"session_id":sid,"block_id":left})).await.unwrap();
        assert_eq!(swap["zoomed"],true);
        assert_eq!(swap["revision"].as_u64(),Some(focus["revision"].as_u64().unwrap()+2));
        let focus=c.call("session.view",session.clone()).await.unwrap();
        assert_eq!(focus["windows"][0]["zoomed_block_id"],left);
        let phone=c.call("session.zoom_block",json!({"session_id":sid,"block_id":next})).await.unwrap();
        assert_eq!(phone["zoomed"],false);
        let focus=c.call("session.view",session).await.unwrap();
        assert_eq!(focus["active_window_id"],*other);
        assert_eq!(focus["windows"][0]["zoomed_block_id"],left);
        assert!(focus["windows"][1]["zoomed_block_id"].is_null());
        server.finish().await;
    }).await.unwrap();
}

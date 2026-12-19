use super::*;

#[tokio::test]
async fn default_splits_balance_the_shared_grid_without_a_desktop() {
    use mpx::rex::workspace::Board;

    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut phone = server.control().await;
        let mut viewer = server.control().await;
        for (initial_ratio, final_ratio, expected) in [
            (None, None, [1. / 3., 1. / 3., 1. / 3.]),
            (Some(0.25), None, [0.25, 0.375, 0.375]),
            (None, Some(0.25), [0.5, 0.125, 0.375]),
            (None, Some(0.5), [0.5, 0.25, 0.25]),
        ] {
            let (sid, _, first) = create(&mut phone).await;
            let session = json!({"session_id":sid});
            for client in [&mut phone, &mut viewer] {
                client
                    .call("session.attach", session.clone())
                    .await
                    .unwrap();
            }
            let split = |anchor: &Value, direction: &str, ratio: Option<f64>| {
                let mut request = json!({
                    "session_id":sid,"anchor_id":anchor,"side":"after",
                    "direction":direction,"layout":cat()
                });
                if let Some(ratio) = ratio {
                    request["ratio"] = json!(ratio);
                }
                request
            };
            let second = phone
                .call(
                    "session.new_split",
                    split(&json!(first), "horizontal", initial_ratio),
                )
                .await
                .unwrap();
            let third = phone
                .call(
                    "session.new_split",
                    split(&second["block_ids"][0], "horizontal", final_ratio),
                )
                .await
                .unwrap();
            phone
                .call(
                    "session.new_split",
                    split(&third["block_ids"][0], "vertical", None),
                )
                .await
                .unwrap();
            let view = viewer.call("session.view", session.clone()).await.unwrap();
            let board = Board::default().with_view(&view).unwrap();
            assert!(board.server_balances_splits);
            assert_eq!(board.panes.len(), 4);
            for (pane, width) in
                board
                    .panes
                    .iter()
                    .zip([expected[0], expected[1], expected[2], expected[2]])
            {
                assert!((pane.rect[2] - width).abs() < 0.0001, "{:?}", pane.rect);
            }
            assert_eq!(board.panes[2].rect[3], 0.5);
            assert_eq!(board.panes[3].rect[1], 0.5);
            phone.call("session.destroy", session).await.unwrap();
        }
        viewer.close().await;
        phone.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn floating_layers_retain_processes_order_and_an_empty_tiled_layout() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::limited(dir.path(),false,rex::Limits{windows:1,..Default::default()}).await;
        let mut c=server.control().await;
        let (s,w,b)=create(&mut c).await;
        let joined=c.call("session.attach",json!({"session_id":s})).await.unwrap();
        let tiled=&joined["view"]["windows"][0]["layers"][0]["layer_id"];
        let view=json!({"session_id":s});
        let bad=c.call("session.new_layer",json!({"session_id":s,"bounds":[0.5,0.5,0.8,0.8],"layout":cat()})).await.unwrap_err();
        assert_eq!(bad.status,400);
        let result=c.call("session.new_layer",json!({"session_id":s,"window_id":w,"bounds":{"x":0.1,"y":0.2,"w":0.7,"h":0.6},"layout":cat(),"focus":true})).await.unwrap();
        let l=&result["layer_id"];
        let f=&result["block_ids"][0];
        let window=&c.call("session.view",view.clone()).await.unwrap()["windows"][0];
        assert_eq!(window["focused_block_id"],*f);
        assert_eq!(window["layers"][1]["layout"]["rect"],json!([0.1,0.2,0.7,0.6]));
        let board=mpx::rex::workspace::Board::default().with_view(&c.call("session.view",view.clone()).await.unwrap()).unwrap();
        let idx=board.focused().unwrap().layer.expect("floating pane");
        let layer=&board.layers[idx];
        assert_eq!(layer.id,*l);
        assert_eq!(layer.rect,[0.1,0.2,0.7,0.6]);
        assert_eq!(board.panes.len(),2);
        let state=json!({"session_id":s,"layer_id":l,"state":"minimized"});
        let rev=c.call("session.set_layer_state",state.clone()).await.unwrap();
        assert_eq!(c.call("session.set_layer_state",state).await.unwrap(),rev);
        let board=board.with_view(&c.call("session.view",view.clone()).await.unwrap()).unwrap();
        assert_eq!(board.focused().unwrap().item.id,b);
        assert!(board.layers[0].minimized);
        assert_eq!(board.panes.len(),1);
        term(&mut c,&s,f.as_str().unwrap(),"write",json!({"data":"still here\n"})).await;
        c.call("session.set_layer_state",json!({"session_id":s,"layer_id":l,"state":"normal","focus":true})).await.unwrap();
        c.call("session.resize_layer",json!({"session_id":s,"layer_id":l,"bounds":[0.4,0.4,0.5,0.5]})).await.unwrap();
        let floated=c.call("session.float_block",json!({"session_id":s,"block_id":b,"bounds":[0.05,0.05,0.6,0.6]})).await.unwrap();
        let raised=&floated["layer_id"];
        c.call("session.lower_layer",json!({"session_id":s,"layer_id":raised,"relative_layer_id":l})).await.unwrap();
        let windows=&c.call("session.view",view.clone()).await.unwrap()["windows"];
        assert_eq!(windows.as_array().unwrap().len(),1);
        let layers=&windows[0]["layers"];
        assert_eq!(layers[0]["layer_id"],*tiled);
        assert!(layers[0]["layout"].is_null());
        assert_eq!(layers[1]["layer_id"],*raised);
        assert_eq!(layers[2]["layer_id"],*l);
        assert_eq!(layers[2]["bounds"],json!([0.4,0.4,0.5,0.5]));
        assert_eq!(windows[0]["focused_block_id"],*f);
        c.call("session.raise_layer",json!({"session_id":s,"layer_id":raised})).await.unwrap();
        assert!(c.call("session.close_layer",json!({"session_id":s,"layer_id":tiled})).await.is_err());
        c.call("session.close_layer",json!({"session_id":s,"layer_id":raised})).await.unwrap();
        let windows=&c.call("session.view",view.clone()).await.unwrap()["windows"];
        assert_eq!(windows[0]["window_id"],w);
        assert_eq!(windows[0]["layers"].as_array().unwrap().len(),2);
        assert_eq!(windows[0]["layers"][1]["blocks"][0]["block_id"],*f);
        assert!(term(&mut c,&s,f.as_str().unwrap(),"format",json!({})).await["content"].as_str().unwrap().contains("still here"));
        c.call("session.close_window",json!({"session_id":s,"window_id":w})).await.unwrap();
        assert_eq!(c.call("session.list_blocks",view).await.unwrap()["blocks"],json!([]));
        server.finish().await;
    }).await.unwrap();
}

async fn child_pid(c: &mut Control, s: &str, b: &str) -> u64 {
    term(c, s, b, "process", json!({})).await["child"]["pid"]
        .as_u64()
        .unwrap()
}

#[tokio::test]
async fn undo_close_is_private_and_reopens_live_processes_in_original_layout_order() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),true).await;
        let (mut a,mut b)=(server.control().await,server.control().await);
        let (sid,wid,bid)=create(&mut a).await;
        let session=json!({"session_id":sid});
        a.call("session.attach",session.clone()).await.unwrap();
        b.call("session.attach",session.clone()).await.unwrap();
        let keep=json!({"session_id":sid,"window_id":wid,"keep_last":true,"undoable":true});
        assert_eq!(a.call("block.close",keep.clone()).await.unwrap_err().status,400);
        let created=a.call("session.new_split",json!({"session_id":sid,"anchor_id":bid,"side":"before","direction":"vertical","ratio":0.34,"layout":cat(),"focus":true})).await.unwrap();
        let moved=created["block_ids"][0].as_str().unwrap();
        let pid=child_pid(&mut a,&sid,moved).await;
        a.call("session.new_window",json!({"session_id":sid,"layout":cat(),"focus":false})).await.unwrap();
        let before=a.call("session.view",session.clone()).await.unwrap();
        let ticket=b.ticket(&sid,moved,"terminal").await.unwrap();
        assert_eq!(a.call("block.close",keep).await.unwrap()["block_id"],moved);
        assert!(Data::connect(&server.endpoint,&ticket,LIMIT).await.is_err());
        let visible=b.call("session.list_blocks",session.clone()).await.unwrap();
        assert_eq!(visible["blocks"].as_array().unwrap().len(),2);
        assert!(!visible.to_string().contains(moved));
        assert_eq!(b.call("client.undo_close",json!({})).await.unwrap_err().status,404);
        assert_eq!(b.call("client.undo_close",json!({"client_id":a.welcome["client"]["id"]})).await.unwrap_err().status,400);
        a.call("session.close_window",json!({"session_id":sid,"window_id":wid,"undoable":true})).await.unwrap();
        assert_eq!(a.call("client.undo_close",json!({})).await.unwrap()["block_id"],bid);
        assert_eq!(a.call("client.undo_close",json!({})).await.unwrap()["block_id"],moved);
        let after=a.call("session.view",session.clone()).await.unwrap();
        assert_eq!(after["active_window_id"],wid);
        for field in ["window_id","focused_block_id","label"]{
            assert_eq!(after["windows"][0][field],before["windows"][0][field]);
        }
        assert_eq!(after["windows"][0]["layers"][0]["layout"],before["windows"][0]["layers"][0]["layout"]);
        assert_eq!(after["windows"][0]["layers"][0]["layer_id"],before["windows"][0]["layers"][0]["layer_id"]);
        assert_eq!(child_pid(&mut a,&sid,moved).await,pid);
        assert_eq!(term(&mut a,&sid,moved,"size",json!({})).await["owner"],a.welcome["client"]["id"]);
        assert_eq!(a.call("client.undo_close",json!({})).await.unwrap_err().status,404);
        a.call("block.close",json!({"session_id":sid,"block_id":moved,"undoable":true})).await.unwrap();
        a.call("session.detach",session).await.unwrap();
        assert_eq!(a.call("client.undo_close",json!({})).await.unwrap_err().status,404);
        a.close().await;b.close().await;
        server.finish().await
    }).await.unwrap()
}

#[tokio::test]
async fn undo_destroy_restores_the_session_position_without_restoring_any_attachments() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), true).await;
        let (mut a, mut b) = (server.control().await, server.control().await);
        let (sid, wid, block) = create(&mut a).await;
        let second = create(&mut b).await.0;
        let session = json!({"session_id":sid});
        for c in [&mut a, &mut b] {
            c.call("session.attach", session.clone()).await.unwrap();
        }
        a.call("session.own_block", session.clone()).await.unwrap();
        let pid = child_pid(&mut b, &sid, &block).await;
        a.call("session.destroy", json!({"session_id":sid,"undoable":true}))
            .await
            .unwrap();
        assert_eq!(
            b.call("session.view", session.clone())
                .await
                .unwrap_err()
                .status,
            404
        );
        let list = b.call("session.list", json!({})).await.unwrap();
        assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list["sessions"][0]["session_id"], second);
        assert_eq!(
            a.call("client.undo_close", json!({})).await.unwrap(),
            json!({"session_id":sid,"window_id":wid,"block_id":block})
        );
        let list = b.call("session.list", json!({})).await.unwrap();
        assert_eq!(list["sessions"][0]["session_id"], sid);
        for c in [&mut a, &mut b] {
            assert_eq!(
                c.call("session.view", session.clone())
                    .await
                    .unwrap_err()
                    .status,
                409
            );
        }
        let view = b.call("session.attach", session.clone()).await.unwrap();
        assert!(view["view"]["windows"][0]["layers"][0]["blocks"][0]["owner"].is_null());
        assert_eq!(child_pid(&mut b, &sid, &block).await, pid);
        b.call("session.destroy", json!({"session_id":sid,"undoable":true}))
            .await
            .unwrap();
        b.close().await;
        a.close().await;
        server.finish().await;
        let server = Server::start(dir.path(), true).await;
        let mut c = server.control().await;
        let list = c.call("session.list", json!({})).await.unwrap();
        assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list["sessions"][0]["session_id"], second);
        c.close().await;
        server.finish().await
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn moving_a_multilayer_window_keeps_its_identity_history_and_live_input() {
    timeout(LIMIT,async{
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (from,wid,block)=create(&mut c).await;
        let (to,other,_)=create(&mut c).await;
        for sid in [&from,&to] {c.call("session.attach",json!({"session_id":sid})).await.unwrap();}
        c.call("session.new_split",json!({"session_id":from,"anchor_id":block,"side":"after","direction":"horizontal","layout":cat()})).await.unwrap();
        c.call("session.zoom_block",json!({"session_id":from,"block_id":block})).await.unwrap();
        c.call("session.new_layer",json!({"session_id":from,"window_id":wid,"bounds":[0.1,0.2,0.7,0.5],"layout":cat(),"focus":false})).await.unwrap();
        let before=c.call("session.view",json!({"session_id":from})).await.unwrap();
        let pid=child_pid(&mut c,&from,&block).await;
        let t=c.ticket(&from,&block,"terminal").await.unwrap();
        let mut stream=Data::connect(&server.endpoint,&t,LIMIT).await.unwrap();
        bytes_until(&mut stream,b"\"type\":\"resize\"").await;
        term(&mut c,&from,&block,"write",json!({"data":"before_move"})).await;
        bytes_until(&mut stream,b"before_move").await;
        let mut move_req=json!({"session_id":from,"window_id":wid,"to_session_id":from,"before_window_id":wid,"focus":true});
        assert_eq!(c.call("session.transfer_window",move_req.clone()).await.unwrap_err().status,400);
        move_req["to_session_id"]=json!(to);
        assert_eq!(c.call("session.transfer_window",move_req.clone()).await.unwrap_err().status,404);
        assert_eq!(child_pid(&mut c,&from,&block).await,pid);
        move_req["before_window_id"]=json!(other);
        let result=c.call("session.transfer_window",move_req).await.unwrap();
        assert!(result["to_revision"].is_u64());
        assert_eq!(c.call("session.view",json!({"session_id":from})).await.unwrap()["windows"],json!([]));
        assert!(c.ticket(&from,&block,"terminal").await.is_err());
        assert!(stream.resume(&server.endpoint,LIMIT).await.is_err());
        let after=c.call("session.view",json!({"session_id":to})).await.unwrap();
        assert_eq!(after["active_window_id"],wid);
        let w=&after["windows"][0];
        for key in ["label","window_id","focused_block_id","zoomed_block_id"] {
            assert_eq!(w[key],before["windows"][0][key]);
        }
        for i in 0..2{
            let l=&w["layers"][i];
            assert_eq!(l["layout"],before["windows"][0]["layers"][i]["layout"]);
            assert_eq!(l["layer_id"],before["windows"][0]["layers"][i]["layer_id"]);
            assert_eq!(l["blocks"][0]["owner"],c.welcome["client"]["id"]);
        }
        assert_eq!(child_pid(&mut c,&to,&block).await,pid);
        let t=c.ticket(&to,&block,"terminal").await.unwrap();
        let mut fresh=Data::connect(&server.endpoint,&t,LIMIT).await.unwrap();
        bytes_until(&mut fresh,b"\"type\":\"resize\"").await;
        term(&mut c,&to,&block,"write",json!({"data":"_after_move"})).await;
        bytes_until(&mut fresh,b"_after_move").await;
        assert!(term(&mut c,&to,&block,"format",json!({})).await["content"].as_str().unwrap().contains("before_move_after_move"));
        fresh.close().await;c.close().await;
        server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn detached_block_keeps_its_process_and_can_be_split_back_in() {
    timeout(LIMIT,async {
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (sid,_,anchor)=create(&mut c).await;
        let session=json!({"session_id":sid});
        c.call("session.attach",session.clone()).await.unwrap();
        let created=c.call("session.new_split",json!({"session_id":sid,"anchor_id":anchor,"direction":"vertical","side":"after","layout":cat(),"focus":true})).await.unwrap();
        let block=created["block_ids"][0].as_str().unwrap();
        let pid=child_pid(&mut c,&sid,block).await;
        c.call("session.detach_block",json!({"session_id":sid,"block_id":block})).await.unwrap();
        let list=c.call("session.list_blocks",session.clone()).await.unwrap();
        let detached=list["blocks"].as_array().unwrap().iter().find(|item|item["block_id"]==block).unwrap();
        assert_eq!(detached["placement"],"detached");
        let moved=c.call("session.move_block",json!({"session_id":sid,"block_id":block,"anchor_block_id":anchor,"direction":"horizontal","side":"before","ratio":0.4})).await.unwrap();
        assert!(moved["created_split_id"].as_str().unwrap().starts_with("split:"));
        let view=c.call("session.view",session).await.unwrap();
        assert_eq!(view["windows"][0]["layers"][0]["layout"]["split"]["before"]["block_id"],block);
        assert_eq!(child_pid(&mut c,&sid,block).await,pid);
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn arranging_panes_and_windows_keeps_the_focused_shell_alive() {
    timeout(LIMIT, async {
        let dir=temp();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let (sid,wid,left)=create(&mut c).await;
        let session=json!({"session_id":sid});
        c.call("session.attach",session.clone()).await.unwrap();
        let split=c.call("session.new_split",json!({"session_id":sid,"anchor_id":left,"direction":"horizontal","side":"after","layout":cat(),"focus":true})).await.unwrap();
        let right=split["block_ids"][0].as_str().unwrap();
        let pid=child_pid(&mut c,&sid,right).await;
        let second=c.call("session.new_window",json!({"session_id":sid,"layout":cat(),"focus":false})).await.unwrap();
        c.call("session.swap_blocks",json!({"session_id":sid,"block_id":right,"other_block_id":left})).await.unwrap();
        c.call("session.move_window",json!({"session_id":sid,"window_id":wid})).await.unwrap();
        let view=c.call("session.view",session.clone()).await.unwrap();
        let w=&view["windows"][1];
        assert_eq!(view["windows"][0]["window_id"],second["window_id"]);
        assert_eq!(view["active_window_id"],wid);
        assert_eq!(w["window_id"],wid);
        let split=&w["layers"][0]["layout"]["split"];
        assert_eq!(split["before"]["block_id"],right);
        assert_eq!(split["after"]["block_id"],left);
        assert_eq!(w["focused_block_id"],right);
        assert_eq!(child_pid(&mut c,&sid,right).await,pid);
        c.call("session.move_window",json!({"session_id":sid,"window_id":wid,"before_window_id":second["window_id"]})).await.unwrap();
        let view=c.call("session.view",session).await.unwrap();
        assert_eq!(view["windows"][0]["window_id"],wid);
        assert_eq!(view["active_window_id"],wid);
        let same=c.call("session.move_window",json!({"session_id":sid,"window_id":wid,"before_window_id":wid})).await.unwrap_err();
        assert_eq!(same.status,400);
        let same=c.call("session.swap_blocks",json!({"session_id":sid,"block_id":right,"other_block_id":right})).await.unwrap_err();
        assert_eq!(same.status,400);
        c.call("session.zoom_block",json!({"session_id":sid,"block_id":right,"zoom":true})).await.unwrap();
        c.call("session.swap_blocks",json!({"session_id":sid,"block_id":left,"other_block_id":right})).await.unwrap();
        let view=c.call("session.view",json!({"session_id":sid})).await.unwrap();
        assert_eq!(view["windows"][0]["zoomed_block_id"],right);
        let last=&second["block_ids"][0];
        c.call("session.swap_blocks",json!({"session_id":sid,"block_id":right,"other_block_id":last})).await.unwrap();
        let view=c.call("session.view",json!({"session_id":sid})).await.unwrap();
        assert_eq!(view["active_window_id"],second["window_id"]);
        assert_eq!(view["windows"][1]["focused_block_id"],right);
        assert!(view["windows"][0]["zoomed_block_id"].is_null());
        assert_eq!(child_pid(&mut c,&sid,right).await,pid);
        c.call("session.swap_blocks",json!({"session_id":sid,"block_id":left,"other_block_id":last})).await.unwrap();
        let view=c.call("session.view",json!({"session_id":sid})).await.unwrap();
        assert_eq!(view["active_window_id"],second["window_id"]);
        assert_eq!(view["windows"][0]["focused_block_id"],left);
        c.call("session.close_window",json!({"session_id":sid,"window_id":wid})).await.unwrap();
        let listed = c.call("session.list_blocks",json!({"session_id":sid})).await.unwrap();
        assert_eq!(listed["blocks"].as_array().unwrap().len(),1);
        assert_eq!(listed["blocks"][0]["block_id"],right);
        assert_eq!(listed["blocks"][0]["window_id"],second["window_id"]);
        let stale = c.call("session.describe_block",json!({"session_id":sid,"block_id":left})).await.unwrap_err();
        assert_eq!(stale.status,404);
        assert_eq!(child_pid(&mut c,&sid,right).await,pid);
        server.finish().await;
    }).await.unwrap();
}

#[tokio::test]
async fn a_phone_split_with_the_default_ratio_unzooms_even_without_moving_focus() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, left) = create(&mut c).await;
        let session = json!({"session_id":sid});
        c.call("session.attach", session.clone()).await.unwrap();
        c.call(
            "session.zoom_block",
            json!({"session_id":sid,"block_id":left,"zoom":true}),
        )
        .await
        .unwrap();
        let zoomed = c.call("session.view", session.clone()).await.unwrap();
        assert_eq!(zoomed["windows"][0]["zoomed_block_id"], left);
        let right = c
            .call(
                "session.new_split",
                json!({
                    "session_id":sid,"anchor_id":left,"direction":"horizontal",
                    "side":"after","ratio":0,"layout":cat(),"focus":false
                }),
            )
            .await
            .unwrap();
        let view = c.call("session.view", session).await.unwrap();
        let window = &view["windows"][0];
        assert!(window["zoomed_block_id"].is_null());
        assert_eq!(window["focused_block_id"], left);
        let split = &window["layers"][0]["layout"]["split"];
        assert_eq!(split["ratio"], 0.5);
        assert_eq!(split["after"]["block_id"], right["block_ids"][0]);
        let bad = c
            .call(
                "session.resize_pane",
                json!({
                    "session_id":sid,"before_block_id":left,"after_block_id":right["block_ids"][0],
                    "direction":"horizontal","ratio":0
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(bad.status, 400);
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn breaking_a_split_preserves_the_process_and_rejects_a_stale_source_tab() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, wid, left) = create(&mut c).await;
        let session = json!({"session_id":sid});
        c.call("session.attach", session.clone()).await.unwrap();
        let split = c
            .call(
                "session.new_split",
                json!({
                    "session_id":sid,"anchor_id":left,"direction":"horizontal",
                    "side":"after","layout":cat(),"focus":true
                }),
            )
            .await
            .unwrap();
        let right = split["block_ids"][0].as_str().unwrap();
        let pid = child_pid(&mut c, &sid, right).await;
        let mut source = json!({"session_id":sid,"window_id":wid,"block_id":right});
        let moved = c
            .call("session.mpx_break_pane", source.clone())
            .await
            .unwrap();
        assert_ne!(moved["window_id"], wid);
        assert_eq!(child_pid(&mut c, &sid, right).await, pid);
        assert_eq!(
            c.call("session.mpx_break_pane", source.clone())
                .await
                .unwrap_err()
                .status,
            409
        );
        source["window_id"] = moved["window_id"].clone();
        assert_eq!(
            c.call("session.mpx_break_pane", source)
                .await
                .unwrap_err()
                .status,
            409
        );
        let view = c.call("session.view", session).await.unwrap();
        assert_eq!(view["active_window_id"], moved["window_id"]);
        assert_eq!(view["windows"].as_array().unwrap().len(), 2);
        assert_eq!(view["windows"][0]["layers"][0]["layout"]["block_id"], left);
        assert_eq!(view["windows"][1]["layers"][0]["layout"]["block_id"], right);
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_new_split_prevents_a_reviewed_last_pane_close_and_an_over_limit_move() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::limited(
            dir.path(),
            false,
            rex::Limits {
                windows: 1,
                ..Default::default()
            },
        )
        .await;
        let mut c = server.control().await;
        let (sid, wid, left) = create(&mut c).await;
        let session = json!({"session_id":sid});
        let initial = c.call("session.attach", session.clone()).await.unwrap();
        let mut reviewed = json!({
            "session_id":sid, "window_id":wid, "block_id":left,
            "revision":initial["view"]["revision"], "undoable":true
        });
        c.call(
            "session.new_split",
            json!({
                "session_id":sid, "anchor_id":left, "direction":"horizontal",
                "side":"after", "layout":cat(), "focus":false
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            c.call("session.mpx_close_last", reviewed.clone())
                .await
                .unwrap_err()
                .status,
            409
        );
        let next = c.call("session.view", session.clone()).await.unwrap();
        reviewed["revision"] = next["revision"].clone();
        assert_eq!(
            c.call("session.mpx_close_last", reviewed.clone())
                .await
                .unwrap_err()
                .status,
            409
        );
        assert_eq!(
            c.call("session.mpx_break_pane", reviewed)
                .await
                .unwrap_err()
                .status,
            409
        );
        let after = c.call("session.view", session).await.unwrap();
        assert_eq!(after["windows"], next["windows"]);
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_short_undo_deadline_expires_before_an_earlier_longer_one() {
    timeout(LIMIT, async {
        let dir = temp();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, wid, left) = create(&mut c).await;
        let session = json!({"session_id":sid});
        c.call("session.attach", session.clone()).await.unwrap();
        let split = c
            .call(
                "session.new_split",
                json!({
                    "session_id":sid, "anchor_id":left, "direction":"vertical",
                    "side":"after", "layout":cat(), "focus":true
                }),
            )
            .await
            .unwrap();
        let moved = &split["block_ids"][0];
        let mut close = json!({"session_id":sid, "block_id":moved, "undoable":true});
        for bad in [0, 60_001] {
            close["mpx_undo_ms"] = json!(bad);
            assert_eq!(
                c.call("block.close", close.clone())
                    .await
                    .unwrap_err()
                    .status,
                400
            );
        }
        close["mpx_undo_ms"] = json!(30_000);
        c.call("block.close", close).await.unwrap();
        let second = c
            .call(
                "session.new_window",
                json!({"session_id":sid, "layout":cat()}),
            )
            .await
            .unwrap();
        c.call(
            "session.close_window",
            json!({
                "session_id":sid, "window_id":second["window_id"],
                "undoable":true, "mpx_undo_ms":20
            }),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(60)).await;
        let restored = c.call("client.undo_close", json!({})).await.unwrap();
        assert_eq!(restored["window_id"], wid);
        let after = c.call("session.view", session).await.unwrap();
        assert_eq!(after["windows"].as_array().unwrap().len(), 1);
        assert_eq!(
            after["windows"][0]["layers"][0]["blocks"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            c.call("client.undo_close", json!({}))
                .await
                .unwrap_err()
                .status,
            404
        );
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap();
}

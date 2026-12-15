//! The initiating control socket is both requester and responder while a
//! Lua action is suspended. Use wire messages to exercise interleaving.
use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const ACTIONS: &str = r#"
rex.action{name="ask",title="Ask",run=function(ctx,p)
    local name=rex.servers()[1]
    rex.client.queue("mark",{name=name})
    local result,err=rex.server(name).call("session.list")
    if err then return {failure=err} end
    rex.client.queue("mark",{name=rex.servers()[1]})
    return {value=result.value,server=ctx.server,client=ctx.client_id,origin=ctx.origin}
end}
rex.action{name="here",title="Here",run=function() return true end}
rex.action{name="size",title="Size",run=function(ctx)
    return rex.block():size()
end}
"#;

type Socket = WebSocketStream<Box<dyn mpx::ipc::AsyncStream>>;

async fn next(ws: &mut Socket) -> Value {
    loop {
        if let Message::Text(s) = ws.next().await.unwrap().unwrap() {
            return serde_json::from_str(&s).unwrap();
        }
    }
}
async fn send(ws: &mut Socket, id: &str, method: &str, payload: Value) {
    ws.send(Message::text(
        json!({"type":"request","method":method,"payload":payload,"id":id}).to_string(),
    ))
    .await
    .unwrap();
}
async fn socket(server: &Server) -> (Socket, Value) {
    let t = server.endpoint.dial(false).await.unwrap();
    let mut request = "ws://localhost/api/control".into_client_request().unwrap();
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", rex::CONTROL.parse().unwrap());
    let (mut ws, _) = client_async(request, t.stream).await.unwrap();
    ws.send(Message::text(
        json!({"type":"hello","api_revision":31,"client":{"kind":"app","name":"Test"}}).to_string(),
    ))
    .await
    .unwrap();
    let welcome = next(&mut ws).await;
    (ws, welcome["client"]["id"].clone())
}

async fn ask(server: &Server, name: &str, target: &str) -> (Socket, Value, Value) {
    let (mut ws, client) = socket(server).await;
    send(
        &mut ws,
        "one",
        "client.action",
        json!({"action":"ask","server":name,"servers":[{"name":name,"id":target}]}),
    )
    .await;
    let event = next(&mut ws).await;
    assert_eq!(event["payload"]["type"], "client_call_requested", "{event}");
    let p = &event["payload"]["payload"];
    assert_eq!(p["method"], "session.list");
    assert!(p.get("args").is_none());
    assert_eq!(p["server"], target);
    (ws, client, p["call_id"].clone())
}
async fn answer(ws: &mut Socket, reply: Value) -> Value {
    send(ws, "reply", "client.reply", reply).await;
    let (a, b) = (next(ws).await, next(ws).await);
    let (ack, out) = if a["id"] == "reply" { (a, b) } else { (b, a) };
    assert_eq!(ack["payload"], json!({}), "{ack}");
    assert_eq!(out["id"], "one");
    assert_eq!(out["seq"], 0);
    assert!(out["payload"].get("ordered_after").is_none());
    out["payload"].clone()
}

#[tokio::test]
async fn server_routes_and_queued_actions_are_private_to_each_suspended_invocation() {
    timeout(LIMIT,async{
        let dir=temp();
        std::fs::write(dir.path().join("init.lua"),ACTIONS).unwrap();
        let server=Server::start(dir.path(),false).await;
        let (mut first,client,id)=ask(&server,"east","door-a").await;
        let (mut second,_,other)=ask(&server,"west","door-b").await;
        send(&mut second,"wrong","client.reply",json!({"call_id":id,"result":1})).await;
        assert_eq!(next(&mut second).await["error"]["status"],404);
        let out=answer(&mut first,json!({"call_id":id,"result":{"value":42}})).await;
        assert_eq!(out["result"],json!({"value":42,"server":"east","client":client,"origin":"api"}));
        assert_eq!(out["client_actions"],json!([{"action":"mark","args":{"name":"east"}},{"action":"mark","args":{"name":"east"}}]));
        let failed=answer(&mut second,json!({"call_id":other,"error":{"code":"not_found","message":"gone"}})).await;
        assert_eq!(failed["result"],json!({"failure":"gone"}));
        assert_eq!(failed["client_actions"][0]["args"]["name"],"west");
        send(&mut first,"rejected","client.action",json!({"action":"here","origin":"script"})).await;
        assert_eq!(next(&mut first).await["error"]["status"],400);
        send(&mut first,"status","server.status",json!({})).await;
        assert_eq!(next(&mut first).await["id"],"status");
        send(&mut first,"last","client.action",json!({"action":"here"})).await;
        assert_eq!(next(&mut first).await["payload"],json!({"ordered_after":"rejected","client_actions":[]}));
        first.close(None).await.unwrap();
        second.close(None).await.unwrap();
        server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn a_remote_default_block_belongs_to_the_declared_server_and_cannot_fall_back_to_local() {
    timeout(LIMIT,async{
        let dir=temp();
        std::fs::write(dir.path().join("init.lua"),ACTIONS).unwrap();
        let server=Server::start(dir.path(),false).await;
        let mut c=server.control().await;
        let work=json!({"name":"Build","id":"link-1"});
        for bad in [json!({}),json!([work,work]),json!([{"name":"Build"}]),json!([{"id":"link-1"}]),json!([])] {
            assert_eq!(c.call("client.action",json!({"action":"size","servers":bad,"server":"Build"})).await.unwrap_err().status,400);
        }
        let sid="session:019a2f7e-5b1c-7d3e-9f40-6a8b2c1d0e57";
        let bid="block:019a2f7e-5b1c-7d3e-9f40-6a8b2c1d0e58";
        let (mut ws,_)=socket(&server).await;
        send(&mut ws,"one","client.action",json!({"action":"size","servers":[work],"server":"Build","session_id":sid,"block_id":bid})).await;
        let event=next(&mut ws).await;
        let p=&event["payload"]["payload"];
        assert_eq!(p["method"],"com.superlogical.terminal.size","{event}");
        assert_eq!(p["server"],"link-1");
        assert_eq!(p["args"],json!({"session_id":sid,"block_id":bid,"args":{}}));
        let out=answer(&mut ws,json!({"call_id":p["call_id"],"result":{"columns":39}})).await;
        assert_eq!(out["result"]["columns"],39);
        ws.close(None).await.unwrap();
        c.close().await;
        server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn single_host_clients_decline_cross_host_calls_and_finish_the_action() {
    timeout(LIMIT, async {
        let dir = temp();
        let code = r#"
            rex.action{name="probe",title="Probe",run=function()
                local _,err = rex.server("Untrusted").call("session.list")
                assert(rex.session.set_label{label=err or "unexpected success"})
            end}
        "#;
        std::fs::write(dir.path().join("init.lua"), code).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut c = server.control().await;
        let (sid, _, _) = create(&mut c).await;
        let (tx, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            pin: None,
            preferred: Some(sid.clone()),
            autostart: false,
        }
        .start();
        assert!(matches!(updates.recv().await, Some(Update::State(_))));
        tx.call(
            &sid,
            "client.action",
            json!({
                "action":"probe","servers":[{"name":"Untrusted","id":"ssh://untrusted.invalid"}]
            }),
        )
        .unwrap();
        loop {
            let update = updates.recv().await.unwrap();
            let Update::State(board) = update else {
                panic!("{update:?}")
            };
            if board.selected().unwrap().label == "cross-host calls are disabled" {
                break;
            }
        }
        tx.detach().await;
        c.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

use super::*;

const PROMPTS: &str = r#"
rex.action{name="fruit",title="Fruit",run=function()
    local value,why=rex.ui.pick{title="Fruit",items={"Apple","Pear"},timeout=1}
    return value or why
end}
rex.action{name="branch",title="Branch",run=function()
    local value,why=rex.ui.input{title="Branch",timeout=.06}
    return value or why
end}
"#;

async fn cli(server: &Server) -> Control {
    server
        .endpoint
        .dial(false)
        .await
        .unwrap()
        .control(LIMIT, "cli")
        .await
        .unwrap()
}

async fn event(app: &mut Control, kind: &str) -> Value {
    let e = app.next_event().await.unwrap();
    assert_eq!(e["payload"]["type"], kind);
    e["payload"]["payload"].clone()
}

async fn ask(control: &mut Control, name: &str) -> Value {
    control
        .call("client.action", json!({"action":name}))
        .await
        .unwrap()["result"]
        .clone()
}

#[tokio::test]
async fn only_the_first_valid_answer_wins_and_other_apps_dismiss_the_prompt() {
    timeout(LIMIT, async {
        let dir = temp();
        std::fs::write(dir.path().join("init.lua"), PROMPTS).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut source = cli(&server).await;
        assert_eq!(ask(&mut source, "fruit").await, "no_client");
        let (mut a, mut b) = (server.control().await, server.control().await);
        let task = tokio::spawn(async move { ask(&mut source, "fruit").await });
        let req = event(&mut a, "client_prompt_requested").await;
        let other = event(&mut b, "client_prompt_requested").await;
        assert_eq!(req["action"], "fruit");
        assert_eq!(req["prompt"]["items"][0]["title"], "Apple");
        let mut outsider = cli(&server).await;
        let answer = json!({"call_id":req["call_id"],"result":{"ids":["Pear"]}});
        assert_eq!(
            outsider
                .call("client.reply", answer.clone())
                .await
                .unwrap_err()
                .status,
            404
        );
        let bad = json!({"call_id":req["call_id"],"result":{"ids":["Grape"]}});
        assert_eq!(a.call("client.reply", bad).await.unwrap_err().status, 400);
        a.call("client.reply", answer.clone()).await.unwrap();
        assert_eq!(task.await.unwrap(), "Pear");
        assert_eq!(
            event(&mut b, "client_prompt_ended").await,
            json!({"call_id":other["call_id"],"reason":"answered"})
        );
        assert_eq!(
            a.call("client.reply", answer).await.unwrap_err().status,
            404
        );
        a.close().await;
        b.close().await;
        outsider.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn prompts_release_the_script_on_timeout_refusal_disconnect_and_action_cancellation() {
    timeout(LIMIT,async {
        let dir=temp();
        std::fs::write(dir.path().join("init.lua"),PROMPTS).unwrap();
        let server=Server::start(dir.path(),false).await;
        let mut source=cli(&server).await;
        let mut app=server.control().await;
        assert_eq!(ask(&mut source,"branch").await,"timeout");
        let req=event(&mut app,"client_prompt_requested").await;
        assert_eq!(req["timeout_ms"],60);
        assert_eq!(event(&mut app,"client_prompt_ended").await["reason"],"timeout");
        let (reply,())=tokio::join!(ask(&mut source,"fruit"),async{
            let req=event(&mut app,"client_prompt_requested").await;
            app.call("client.reply",json!({"call_id":req["call_id"],"error":{"code":"not_supported","message":"Unavailable"}})).await.unwrap();
        });
        assert_eq!(reply,"unsupported");
        let task=tokio::spawn(async move{ask(&mut source,"fruit").await});
        event(&mut app,"client_prompt_requested").await;
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(event(&mut app,"client_prompt_ended").await["reason"],"cancelled");
        let mut source=cli(&server).await;
        let (reply,())=tokio::join!(ask(&mut source,"fruit"),async{
            event(&mut app,"client_prompt_requested").await;
            app.close().await;
        });
        assert_eq!(reply,"no_client");
        source.close().await;
        server.finish().await;
    }).await.unwrap()
}

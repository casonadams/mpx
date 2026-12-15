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

use mpx::keys::{Event, KeyCode as K, KeyEvent, KeyModifiers as M};
use mpx::rex::{
    hosts::Profiles,
    tui::{Console, Mode},
    workspace::Launch,
};
use mpx::vt::VtScreen;

async fn console(server: &Server, dir: &Path) -> Console {
    let launch = Launch {
        host: "Local".into(),
        local: server.endpoint.clone(),
        session: Some("dev".into()),
        autostart: false,
    };
    let mut c = Console::launch(
        &Config::default(),
        Profiles::default(),
        launch,
        dir.join("hosts"),
        (80, 24),
    )
    .unwrap();
    wait_for(&mut c, Mode::Normal).await;
    c
}

async fn wait_for(c: &mut Console, mode: Mode) {
    while c.app.mode != mode {
        c.next().await.unwrap();
    }
}

fn key(c: &mut Console, key: K, mods: M) {
    c.input(Event::Key(KeyEvent::new(key, mods))).unwrap();
}

#[tokio::test]
async fn a_palette_action_can_wait_for_its_own_tui_on_the_same_control_connection() {
    timeout(LIMIT,async {
        let dir=temp();
        std::fs::write(dir.path().join("init.lua"),r#"
rex.bind("ctrl+g","plan")
rex.action{name="plan",title="Plan",run=function()
    local name=assert(rex.ui.input{title="Name",placeholder="Release",value="v0",timeout=1})
    local picks=assert(rex.ui.pick{title="Stage",items={{id="docs",selected=true},"test","ship"},multiple=true,timeout=1})
    assert(rex.session.set_label{label=name.."-"..table.concat(picks,"-")})
end}
"#).unwrap();
        let server=Server::start(dir.path(),false).await;
        let mut source=cli(&server).await;
        let _=create(&mut source).await;
        let mut c=console(&server,dir.path()).await;
        let mut term=VtScreen::live(80,24);
        key(&mut c,K::Char('g'),M::CONTROL);
        wait_for(&mut c,Mode::Question).await;
        term.feed(&c.app.frame().unwrap());
        let shown=term.snapshot();
        assert!(shown.contains("plan") && shown.contains("Name") && shown.contains("v0"),"{shown}");
        key(&mut c,K::Char('u'),M::CONTROL);
        c.input(Event::Paste("v2".into())).unwrap();
        key(&mut c,K::Enter,M::NONE);
        wait_for(&mut c,Mode::Question).await;
        key(&mut c,K::Down,M::NONE);
        key(&mut c,K::Tab,M::NONE);
        term.feed(&c.app.frame().unwrap());
        let shown=term.snapshot();
        assert!(shown.contains("[x] docs")&&shown.contains("[x] test")&&shown.contains("[ ] ship"),"{shown}");
        key(&mut c,K::Enter,M::NONE);
        while !c.app.board().sessions.iter().any(|s|s.label=="v2-docs-test") {
            c.next().await.unwrap();
        }
        assert_eq!(c.app.mode,Mode::Normal);
        source.close().await;
        server.finish().await;
    }).await.unwrap()
}

#[tokio::test]
async fn an_external_prompt_cannot_take_keystrokes_from_a_host_search() {
    timeout(LIMIT, async {
        let dir = temp();
        std::fs::write(dir.path().join("init.lua"), PROMPTS).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut source = cli(&server).await;
        create(&mut source).await;
        let mut c = console(&server, dir.path()).await;
        key(&mut c, K::Char('b'), M::CONTROL);
        for ch in ['s', '/', 'd'] {
            key(&mut c, K::Char(ch), M::NONE);
        }
        let response = ask(&mut source, "fruit");
        tokio::pin!(response);
        let why = loop {
            tokio::select! {
                reply = &mut response => break reply,
                event = c.next() => {
                    event.unwrap();
                    assert_eq!(c.app.mode, Mode::Picker);
                },
            }
        };
        assert_eq!(why, "unsupported");
        key(&mut c, K::Char('e'), M::NONE);
        assert_eq!(c.app.filter, "de");
        assert!(c.app.searching);
        drop(c);
        server.finish().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_workspace_that_cannot_display_a_prompt_releases_the_caller_and_stays_usable() {
    timeout(LIMIT, async {
        let dir = temp();
        std::fs::write(dir.path().join("init.lua"), PROMPTS).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut source = cli(&server).await;
        let (sid, _, _) = create(&mut source).await;
        let (sender, mut updates) = Connect {
            endpoints: vec![server.endpoint.clone()],
            pin: None,
            preferred: Some(sid),
            autostart: false,
        }
        .start();
        assert!(matches!(updates.recv().await, Some(Update::State(_))));
        for expected in ["unsupported", "cancelled"] {
            let (result, ()) = tokio::join!(ask(&mut source, "fruit"), async {
                loop {
                    match updates.recv().await {
                        Some(Update::Question(q)) => {
                            if expected == "cancelled" {
                                q.cancel();
                            }
                            break;
                        }
                        Some(Update::State(_) | Update::QuestionEnded) => (),
                        other => panic!("expected a prompt, got {other:?}"),
                    }
                }
            });
            assert_eq!(result, expected);
        }
        sender.detach().await;
        source.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_prompt_from_elsewhere_can_be_cancelled_or_answered_by_another_device() {
    timeout(LIMIT, async {
        let dir = temp();
        std::fs::write(dir.path().join("init.lua"), PROMPTS).unwrap();
        let server = Server::start(dir.path(), false).await;
        let mut source = cli(&server).await;
        let _ = create(&mut source).await;
        let mut c = console(&server, dir.path()).await;
        let (result, ()) = tokio::join!(ask(&mut source, "fruit"), async {
            wait_for(&mut c, Mode::Question).await;
            key(&mut c, K::Esc, M::NONE);
        });
        assert_eq!(result, "cancelled");
        let mut phone = server.control().await;
        let (result, ()) = tokio::join!(ask(&mut source, "fruit"), async {
            let other = event(&mut phone, "client_prompt_requested").await;
            wait_for(&mut c, Mode::Question).await;
            phone
                .call(
                    "client.reply",
                    json!({"call_id":other["call_id"],"result":{"ids":["Apple"]}}),
                )
                .await
                .unwrap();
            wait_for(&mut c, Mode::Expired).await;
            c.input(Event::Paste("late text".into())).unwrap();
            key(&mut c, K::Esc, M::NONE);
        });
        assert_eq!(result, "Apple");
        assert_eq!(c.app.mode, Mode::Normal);
        phone.close().await;
        source.close().await;
        server.finish().await;
    })
    .await
    .unwrap()
}

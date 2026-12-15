use mpx::rex::targets::Index;
use serde_json::{Value, json};

fn index() -> Index {
    let mut index = Index::default();
    for name in ["dev", "test"] {
        index.add(&json!({"session_id":format!("session:{name}"),"label":name,"active_window_id":format!("window:{name}1"),
            "windows":[
                {"window_id":format!("window:{name}1"),"label":"2","focused_block_id":format!("block:{name}abcdef"),"layers":[{"blocks":[{"block_id":format!("block:{name}abcdef"),"label":"Editor"}]}]},
                {"window_id":format!("window:{name}2"),"label":"Console","layers":[]}
            ]}),&[json!({"block_id":format!("block:{name}123456"),"label":"daemon"})]);
    }
    index.client(
        "client:c1",
        &json!({"kind":"app","name":"Rex.app","label":"Phone"}),
        vec!["session:dev".into()],
    );
    index
}

fn results(p: Value) -> Value {
    index().search(&p, false).unwrap()["results"].take()
}

#[test]
fn label_beats_ordinal_and_context_follows_block_even_across_sessions() {
    let r = results(
        json!({"kinds":["window"],"queries":["2","CONSOLE","1",""],"context":{"block_id":"block:devabcdef","session_id":"session:test"}}),
    );
    assert_eq!(r[0]["target"]["window_id"], "window:dev1");
    assert_eq!(r[1]["target"]["ordinal"], 2);
    assert_eq!(r[2]["target"]["label"], "2");
    assert_eq!(r[3]["target"], r[2]["target"]);
    let r = results(
        json!({"kinds":["session"],"queries":["block:test123456","","123456"],"context":{"block_id":"block:devabcdef"}}),
    );
    assert_eq!(r[0]["target"]["label"], "test");
    assert_eq!(r[1]["target"]["label"], "dev");
    assert_eq!(r[2]["status"], "not_found");
}

#[test]
fn scopes_limit_defaults_and_suffixes_and_never_choose_between_duplicates() {
    let r = results(json!({"kinds":["block"],"queries":["Editor","","cdef"]}));
    for v in r.as_array().unwrap() {
        assert_eq!(v["status"], "ambiguous");
    }
    assert_eq!(r[0]["candidates"][0]["where"], "window 1 of dev");
    let r = results(
        json!({"kinds":["block"],"queries":["daemon","cdef","def","block:testabcdef"],"scope":{"session":"dev"}}),
    );
    assert_eq!(r[0]["target"]["where"], "detached");
    assert_eq!(r[1]["target"]["label"], "Editor");
    assert_eq!(r[2]["status"], "not_found");
    assert_eq!(r[3]["status"], "not_found");
    let r = results(
        json!({"kinds":["block"],"queries":["daemon",""],"scope":{"session":"dev","window":"1"}}),
    );
    assert_eq!(r[0]["status"], "not_found");
    assert_eq!(r[1]["target"]["block_id"], "block:devabcdef");
    let r = results(json!({"kinds":["client"],"queries":[""]}));
    assert_eq!(r[0]["target"]["label"], "Phone");
}

#[test]
fn selectors_explain_which_scope_or_default_prevented_a_match() {
    let r = results(json!({"kinds":["block"],"queries":[""]}));
    assert_eq!(
        r[0]["reason"],
        "multiple sessions are available. Pass -s to select one"
    );
    assert_eq!(r[0]["candidates"][0]["kind"], "session");
    let r = results(json!({"kinds":["window","block"],"queries":["unknown"]}));
    assert_eq!(r[0]["reason"], "no window or block matched");
    let r = results(json!({"scope":{"session":"gone"},"kinds":["window"],"queries":["1"]}));
    assert_eq!(r[0]["reason"], "session scope: session \"gone\" not found");
    let r = results(json!({"scope":{"window":"Console"},"kinds":["block"],"queries":["daemon"]}));
    assert_eq!(
        r[0]["reason"],
        "window scope: window \"Console\" is ambiguous"
    );
    let empty = Index::default();
    for (kind, reason) in [
        ("session", "no sessions"),
        ("client", "no app client is connected"),
    ] {
        let r = empty
            .search(&json!({"kinds":[kind],"queries":["","foo"]}), false)
            .unwrap();
        assert_eq!(r["results"][0]["reason"], reason);
        assert!(r["results"][1].get("reason").is_none());
    }
}

#[test]
fn completion_and_invalid_queries() {
    let i = index();
    let v = i
        .search(
            &json!({"kinds":["block"],"prefix":"e","scope":{"session":"dev"}}),
            true,
        )
        .unwrap();
    assert_eq!(v["completions"][0]["value"], "Editor");
    let v = i
        .search(
            &json!({"kinds":["window","block"],"prefix":"","scope":{"session":"nobody"}}),
            true,
        )
        .unwrap();
    assert_eq!(v["completions"], json!([]));
    for q in [
        json!({}),
        json!({"kinds":["client","session"]}),
        json!({"kinds":["block","block"]}),
        json!({"kinds":["window"],"queries":["x\n"]}),
        json!({"kinds":["session"],"scope":{},"queries":["dev"]}),
        json!({"kinds":["block"],"queries":[]}),
    ] {
        assert!(i.search(&q, false).is_err());
    }
}

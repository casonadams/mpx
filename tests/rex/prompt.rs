use mpx::rex::prompt::{Prompt, timeout};
use serde_json::{Value, json};
use std::time::Duration;

#[test]
fn a_picker_returns_ids_in_display_order_and_keeps_custom_text_distinct() {
    let mut options = json!({"title":"Release", "multiple":true,
        "items":["first",{"id":"second","title":"First","detail":"staged","selected":true}]});
    let multiple = Prompt::read("pick", &options).unwrap();
    assert_eq!(
        multiple.answer(&json!({"ids":["second","first"]})).unwrap(),
        json!({"value":["first","second"]})
    );
    assert_eq!(
        multiple.answer(&json!({"ids":[]})).unwrap(),
        json!({"value":[]})
    );
    for reply in [
        json!({"ids":["first","first"]}),
        json!({"ids":["other"]}),
        json!({"text":"first"}),
        json!({"cancelled":false}),
        json!({"ids":[],"text":"other"}),
    ] {
        assert!(multiple.answer(&reply).is_err());
    }
    options["multiple"] = json!(false);
    options["allow_other"] = json!(true);
    options["items"][1]["selected"] = json!(false);
    let single = Prompt::read("pick", &options).unwrap();
    assert_eq!(
        single.answer(&json!({"ids":["second"]})).unwrap(),
        json!({"value":"second"})
    );
    assert_eq!(
        single.answer(&json!({"text":"second"})).unwrap(),
        json!({"value":{"text":"second"}})
    );
    assert!(single.answer(&json!({"ids":[]})).is_err());
    let input = Prompt::read("input", &json!({"title":"Name","placeholder":"branch"})).unwrap();
    assert_eq!(
        input.answer(&json!({"text":""})).unwrap(),
        json!({"value":""})
    );
    assert_eq!(
        input.answer(&json!({"cancelled":true})).unwrap(),
        json!({"why":"cancelled"})
    );
    assert!(input.answer(&json!({"ids":[]})).is_err());
    assert!(input.answer(&json!({"text":"a\nb"})).is_err());
}

#[test]
fn a_remote_prompt_cannot_inject_controls_or_offer_ambiguous_answers() {
    for invalid in [
        json!({"title":"choose","items":["x",{"id":"x"}]}),
        json!({"title":"x","items":[{"id":"one","subtitle":"\u{1b}7"}]}),
        json!({"title":"x","items":[{"id":"one","selected":true}]}),
        json!({"title":"x","items":[],"multiple":true,"allow_other":true}),
        json!({"title":"x","items":[true]}),
        json!({"title":"x","items":[],"confirm":7}),
        json!({"title":"x","items":vec!["a";2001]}),
    ] {
        assert!(Prompt::read("pick", &invalid).is_err());
        assert!(Prompt::read("input", &invalid).is_err());
    }
    assert!(Prompt::read("exec", &json!({"title":"x"})).is_err());
    assert!(timeout(&json!(-1)).is_err());
    assert!(timeout(&json!(3601)).is_err());
    assert_eq!(timeout(&Value::Null).unwrap(), Duration::from_secs(300));
    assert_eq!(timeout(&json!(0.125)).unwrap(), Duration::from_millis(125));
}

#[test]
fn filtering_never_moves_checks_between_items_and_text_is_an_explicit_choice() {
    use mpx::rex::workspace::Answers;
    let items = json!({"title":"Choose","multiple":true,"items":[
        {"id":"one","title":"A","detail":"Ready","selected":true},
        {"id":"two","title":"B","subtitle":"New","icon":"code"},"Three"
    ]});
    let mut a = Answers::new(Prompt::read("pick", &items).unwrap().into());
    assert_eq!(a.row(0).as_deref(), Some("[x] A  ·  Ready"));
    a.step(999);
    assert_eq!(a.cursor, 2);
    a.edit("nEW".into());
    assert_eq!(a.row(0).as_deref(), Some("[ ] B  ·  New"));
    a.toggle();
    a.edit("ready".into());
    assert_eq!(a.row(0).as_deref(), Some("[x] A  ·  Ready"));
    a.toggle();
    a.edit("miss".into());
    assert!(a.is_empty());
    assert_eq!(a.selection(), Some(json!({"ids":["two"]})));
    let mut a = Answers::new(
        Prompt::read(
            "pick",
            &json!({"title":"Choose","items":["Branch"],"allow_other":true}),
        )
        .unwrap()
        .into(),
    );
    a.edit("\nBr\u{1b}".into());
    assert_eq!(a.selection(), Some(json!({"ids":["Branch"]})));
    a.step(1);
    assert_eq!(a.row(1).as_deref(), Some("Use “Br”"));
    assert_eq!(a.selection(), Some(json!({"text":"Br"})));
    assert_eq!(a.row(2), None);
    let mut a = Answers::new(
        Prompt::read("pick", &json!({"title":"Choose","items":["a"]}))
            .unwrap()
            .into(),
    );
    a.edit("b".into());
    assert!(a.selection().is_none());
}

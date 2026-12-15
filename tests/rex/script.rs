use mpx::rex::{
    bindings, cli,
    script::{Machine, Scripts, Step, load_config},
};
use serde_json::{Value, json};

#[test]
fn overrides_remove_only_the_exact_chord_and_mode_they_name() {
    let config =
        json!({"bindings":[{"keys":["cmd+d"],"action":"pane.close","source":"init.lua:1"}]});
    let req = json!({"defaults":[{"name":"built-in","bindings":[{"keys":["cmd+d"],"action":"pane.split"},
         {"keys":["ctrl+b","a"],"action":"go"},{"keys":["h"],"mode":"copy","action":"left"}]}],
         "overrides":[{"name":"settings","removals":[{"keys":["command+D"],"action":"pane.split"},{"mode":"copy","keys":["h"]}],
         "bindings":[{"keys":["control+B"],"action":"run"}]}],
         "actions":[{"name":"pane.close"},{"name":"run"}],"server_actions":"none"});
    let out = bindings::resolve(&req, &config, &Value::Null).unwrap();
    assert_eq!(out["bindings"].as_array().unwrap().len(), 3);
    assert_eq!(out["bindings"][0]["keys"], json!(["ctrl+b"]));
    assert_eq!(out["bindings"][1]["action"], "pane.close");
    assert_eq!(out["diagnostics"][0]["key"], "ctrl+b a");
    assert_eq!(out["modes"][0]["blocked"], json!([["h"]]));
    assert!(out.get("actions").is_none());
    let duplicate = json!({"defaults":[{"name":"same"}],"overrides":[{"name":"same"}]});
    for p in [
        duplicate,
        json!({"bindings":[]}),
        json!({"client_id":"other"}),
        json!({"defaults":[{"name":"x","bindings":[{"keys":[],"action":"y"}]}]}),
    ] {
        assert!(bindings::resolve(&p, &config, &Value::Null).is_err())
    }
}

#[test]
fn scripts_cannot_access_process_apis_or_expand_unbounded_json() {
    let machine = Machine::new(&json!({}), false).unwrap();
    assert_eq!(machine.start("x","return os==nil and io==nil and debug==nil and load==nil and require==nil and coroutine==nil").unwrap().evaluate().unwrap(),true);
    for source in [
        "return rex.exec({'echo'})",
        "local x={};x.x=x;return x",
        "while true do end",
        "local x={a=1};for i=1,20 do x={x,x} end;return x",
        "return string.rep('1',30000000)",
        "return function()end",
        "return {[false]=0}",
    ] {
        assert!(
            machine.start("x", source).unwrap().evaluate().is_err(),
            "{source}"
        );
    }
    assert!(machine.start("x", "\x1bLua").is_err());
}

#[test]
fn actions_are_typed_before_invocation_and_inline_scripts_can_yield_calls() {
    let args = cli::action_arguments(
        &[
            "text=021".into(),
            "count=2".into(),
            "done=true".into(),
            "data=[1,2]".into(),
        ],
        &json!({"properties":{"text":{"type":"string"},"count":{"type":"integer"}}}),
    )
    .unwrap();
    assert_eq!(
        args,
        json!({"text":"021","count":2,"done":true,"data":[1,2]})
    );
    assert!(cli::action_arguments(&["n=1".into(), "n=2".into()], &Value::Null).is_err());
    assert!(
        cli::action_arguments(
            &["n=1.2".into()],
            &json!({"properties":{"n":{"type":"integer"}}})
        )
        .is_err()
    );
    let machine = Machine::new(
        &json!({"args":args,"session_id":"s","block_id":"block:b"}),
        true,
    )
    .unwrap();
    let mut job = machine
        .start(
            "script.lua",
            r#"
        local block=rex.block()
        local w=assert(block:write{data=rex.args.text})
        local j=rex.json.decode(rex.json.encode({written=w.bytes_written}))
        local a=rex.layout.block{flavor="shell"}
        local split=rex.layout.vertical(.4,a,a)
        assert(rex.session.new_window{layout=split})
        return j
    "#,
        )
        .unwrap();
    let Step::Request(v) = job.advance(Ok(Value::Null)).unwrap() else {
        panic!()
    };
    assert_eq!(v["method"], "com.superlogical.terminal.write");
    assert_eq!(
        v["payload"],
        json!({"session_id":"s","block_id":"block:b","args":{"data":"021"}})
    );
    let Step::Request(v) = job.advance(Ok(json!({"bytes_written":3}))).unwrap() else {
        panic!()
    };
    assert_eq!(v["payload"]["layout"]["split"]["direction"], "vertical");
    assert_eq!(v["payload"]["session_id"], "s");
    let Step::Done(v) = job.advance(Ok(json!({}))).unwrap() else {
        panic!()
    };
    assert_eq!(v, json!({"written":3}));
}

#[test]
fn configuration_reports_source_locations_and_preserves_valid_entries() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        r#"rex.bind("ctrl+g",function() return true end)
rex.bind("ctrl+hoem","pane.zoom")
rex.bind("cmd+d","pane.split",{direction="right"})
rex.action{name="work",title="Open work",run=function() end}"#,
    )
    .unwrap();
    let loaded = load_config(Some(file.path()), 3).unwrap();
    assert!(loaded.contains("work"));
    assert_eq!(loaded.keys(), vec!["ctrl+g"]);
    assert_eq!(loaded.layer["config"]["generation"], 3);
    assert_eq!(loaded.layer["diagnostics"][0]["severity"], "error");
    assert!(
        loaded.layer["diagnostics"][0]["source"]
            .as_str()
            .unwrap()
            .ends_with(":2")
    );
    assert_eq!(loaded.layer["bindings"][1]["args"]["direction"], "right");
    assert!(Scripts::load(&json!({"scripts":[],"session_id":"s"})).is_err());
}

#[test]
fn nullable_action_parameters_keep_text_literal_and_reject_wrong_shapes() {
    let schema = json!({"properties":{
        "id":{"type":["string","null"]},"mode":{"type":["null","string"]},
        "cell":{"type":["integer","null"]},"theme":{"type":["null","object"]},
        "keys":{"type":["null","array"]},"repeat":{"type":["boolean","null"]}
    }});
    let words = [
        "id=0002",
        "mode=true",
        "cell=null",
        "theme={\"scheme\":\"dark\"}",
        "keys=[\"left\"]",
        "repeat=false",
    ]
    .map(str::to_owned);
    assert_eq!(
        cli::action_arguments(&words, &schema).unwrap(),
        json!({"id":"0002","mode":"true","cell":null,"theme":{"scheme":"dark"},"keys":["left"],"repeat":false})
    );
    for word in [
        "cell=8.4",
        "keys=literal",
        "theme=[]",
        "repeat=1",
        "cell=huge",
    ] {
        assert!(
            cli::action_arguments(&[word.to_owned()], &schema).is_err(),
            "{word}"
        );
    }
    let args = cli::action_arguments(&["id=null".into(), "cell=12".into()], &schema).unwrap();
    assert_eq!(args, json!({"id":null,"cell":12}));
}

#[test]
fn local_imports_run_once_with_nested_source_locations_and_a_shared_budget() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("init.lua");
    let keys = dir.path().join("keys");
    std::fs::create_dir(&keys).unwrap();
    std::fs::write(
        keys.join("move.lua"),
        r#"
rex.mode("move",{exclusive=true})
rex.bind("move/h","pane.left")
return { right="move/l" }
"#,
    )
    .unwrap();
    std::fs::write(
        &file,
        r#"
local map=require("keys.move")
assert(map==require("keys.move"))
rex.bind(map.right,"pane.right")
"#,
    )
    .unwrap();
    let cfg = load_config(Some(&file), 43).unwrap();
    let map = bindings::resolve(&json!({}), &cfg.layer, &Value::Null).unwrap();
    assert_eq!(map["modes"], json!([{"name":"move","exclusive":true}]));
    assert_eq!(map["bindings"].as_array().unwrap().len(), 2);
    assert_eq!(map["bindings"][0]["keys"], json!(["l"]));
    assert_eq!(map["bindings"][1]["source"], "keys/move.lua:3");

    for source in [r#"require("keys.move")"#, "while true do end"] {
        std::fs::write(keys.join("move.lua"), source).unwrap();
        assert!(load_config(Some(&file), 44).is_err());
    }
}

#[test]
fn imports_require_a_safe_name_and_an_explicit_local_file() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let path = sub.join("init.lua");
    std::fs::write(dir.path().join("outside.lua"), "return 1").unwrap();
    for module in [
        "../outside",
        "/tmp/a",
        "foo..bar",
        "bad/module",
        ".",
        "outside",
    ] {
        let code = format!("require({module:?})");
        std::fs::write(&path, &code).unwrap();
        assert!(load_config(Some(&path), 1).is_err(), "{module}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../outside.lua", sub.join("outside.lua")).unwrap();
        assert!(load_config(Some(&path), 1).is_err());
    }
    std::fs::write(sub.join("local.lua"), "return 1").unwrap();
    let script = json!({"name":path,"source":"require('local')"});
    assert!(Scripts::load(&json!({"scripts":[script]})).is_err());
    std::fs::write(&path, "require('local')").unwrap();
    assert!(load_config(Some(&path), 1).is_ok());
}

#[test]
fn bindings_can_be_filtered_and_removed_by_identity_target_or_whole_mode() {
    let script = r#"
local function f() return true end
rex.mode("nav",{exclusive=true})
rex.bind("nav/h","pane.left")
rex.unbind("nav/k")
rex.bind("ctrl+g",f)
rex.bind("ctrl+g","pane.zoom")
rex.bind("ctrl+k>m","pane.zoom")
rex.bind("ctrl+k>l","pane.zoom")
rex.bind("alt+a",f)
local b=rex.bindings{key="ctrl+g"}
assert(#b==2 and b[1].fn==f and b[2].action=="pane.zoom")
assert(#rex.bindings{mode="nav"}==1 and rex.modes()[1].exclusive)
assert(rex.unbind(b[1])==1)
assert(rex.unbind("ctrl+g","pane.zoom")==1)
assert(rex.unbind("alt+a",f)==1)
assert(rex.unbind(rex.bindings{key="ctrl+k>l",action="pane.zoom"}[1])==1)
rex.unbind{mode="nav"}
assert(#rex.modes()==0)
rex.bind("move/x","pane.zoom")
"#;
    let cfg = Scripts::load(&json!({"scripts":[{"name":"keys.lua","source":script}]})).unwrap();
    let request = json!({"defaults":[{"name":"app","bindings":[
        {"keys":["ctrl+g"],"action":"pane.zoom"},
        {"keys":["x"],"mode":"nav","action":"pane.left"},
        {"keys":["alt+a"],"action":"pane.right"}
    ]}]});
    let map = bindings::resolve(&request, &cfg.layer, &Value::Null).unwrap();
    assert!(cfg.keys().is_empty());
    assert_eq!(map["modes"], json!([{"name":"move","exclusive":false}]));
    assert_eq!(map["bindings"].as_array().unwrap().len(), 3);
    assert_eq!(map["bindings"][0]["mode"], "move");
    assert_eq!(map["bindings"][1]["keys"], json!(["ctrl+k", "m"]));
    assert_eq!(map["bindings"][2]["action"], "pane.right");
}

#[test]
fn key_callbacks_receive_the_pressed_chord_and_can_remove_themselves() {
    let vm = Machine::new(&json!({}), false).unwrap();
    vm.start(
        "init.lua",
        r#"
local function once(ctx,ev)
    assert(ctx.origin=="key" and ev.keybinding=="g" and ev.prefix[1]=="ctrl+b")
    assert(rex.unbind("ctrl+b>g",once)==1)
    return true
end
rex.bind("ctrl+b>g",once)
"#,
    )
    .unwrap()
    .evaluate()
    .unwrap();
    vm.callback("layer", Value::Null)
        .unwrap()
        .evaluate()
        .unwrap();
    let key =
        json!({"origin":"key","sequence":"ctrl+b>g","prefix":["ctrl+b"],"key":{"key":"key_g"}});
    for handled in [true, false] {
        let reply = vm.callback("key", key.clone()).unwrap().evaluate().unwrap();
        assert_eq!(reply["handled"], handled);
    }
}

#[test]
fn config_diagnostics_keep_valid_bindings_after_invalid_modes_or_early_calls() {
    let script = r#"rex.mode("root")
rex.mode("bad",{exclusive="yes"})
rex.bind("bad#mode/k","pane.zoom")
rex.bind("nav/h",function() end)
rex.bind("ctrl+a>>k","pane.zoom")
rex.session.list()
rex.invoke("missing")
rex.bind("ctrl+a","pane.zoom")
"#;
    let cfg = Scripts::load(&json!({"scripts":[{"name":"keys.lua","source":script}]})).unwrap();
    let issues = cfg.layer["diagnostics"].as_array().unwrap();
    assert_eq!(issues.len(), 7);
    for (i, d) in issues.iter().enumerate() {
        assert_eq!(d["severity"], if i < 5 { "error" } else { "warning" });
        assert_eq!(d["source"], format!("keys.lua:{}", i + 1));
    }
    assert_eq!(cfg.layer["bindings"][0]["keys"], json!(["ctrl+a"]));
}

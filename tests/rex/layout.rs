use mpx::protocol::LayoutPlacement;
use mpx::rex::{SHELL, layout::plan};
use serde_json::json;

fn window() -> LayoutPlacement {
    LayoutPlacement::Window {
        label: "editor".into(),
    }
}

#[test]
fn nested_commands_preserve_argv_and_never_interpolate_shell_code() {
    let command = json!(["printf", "$(oops)", ";", "two words", ""]);
    let p = json!({"layout":{"split":{"direction":"horizontal","ratio":0.4,
        "before":{"block":{"flavor":SHELL,"options":{"command":command,"shell":"none","cwd":"/tmp","exit":{"on_completion":false}}}},
        "after":{"block":{"flavor":SHELL,"label":"log","options":{"command":command,"login":true,"env":{"REX_BLOCK":"bad","VAR":"yes"}}}}
    }}});
    let plan = plan(&p, window(), "unix:///safe", "/bin/sh").unwrap();
    let panes = plan.edit.panes;
    assert_eq!(panes.len(), 2);
    assert_eq!(panes[0].command, "printf");
    assert_eq!(panes[0].args, ["$(oops)", ";", "two words", ""]);
    assert_eq!(panes[0].cwd.as_deref(), Some("/tmp"));
    assert_eq!(panes[0].remain_on_exit, Some(true));
    assert_eq!(panes[1].command, "/bin/sh");
    assert_eq!(
        panes[1].args,
        [
            "-l",
            "-c",
            "exec \"$@\"",
            "/bin/sh",
            "printf",
            "$(oops)",
            ";",
            "two words",
            ""
        ]
    );
    assert!(
        panes[1]
            .env
            .contains(&("REX_BLOCK".into(), plan.blocks[1].block_id.clone()))
    );
    assert!(panes[1].env.contains(&("VAR".into(), "yes".into())));
    assert_eq!(plan.blocks[1].label, "log");
}

#[test]
fn malformed_layout_or_options_fail_before_a_spawn_is_possible() {
    for layout in [
        json!({}),
        json!({"block":{},"split":{}}),
        json!({"split":{"direction":"horizontal","ratio":1}}),
        json!({"split":{"direction":"depth"}}),
        json!({"block":{"flavor":"unsupported"}}),
        json!({"block":{"flavor":SHELL,"options":{"shell":"none"}}}),
        json!({"block":{"flavor":SHELL,"options":{"env":{"A=B":"bad"}}}}),
        json!({"block":{"flavor":SHELL,"options":{"command":["sh","\u{0}"]}}}),
        json!({"block":{"flavor":SHELL,"options":{"command":"no"}}}),
        json!({"block":{"flavor":SHELL,"label":"bad\nlabel"}}),
    ] {
        assert!(plan(&json!({"layout":layout}), window(), "server", "sh").is_err())
    }
}

#[test]
fn shell_options_use_typed_values_and_reject_invalid_launches_before_allocating() {
    let build = |opts: serde_json::Value| {
        plan(
            &json!({"layout":{"block":{"flavor":SHELL,"options":opts}}}),
            window(),
            "unix:///peer",
            "/bin/sh",
        )
    };
    let valid=build(json!({"shell":"/bin/sh","args":["-c","echo hello"],
        "size":{"columns":121,"rows":47,"cell_width_px":10,"cell_height_px":21},
        "env":{"COUNT":123,"DROP_ME":null,"OLD":false,"TERM":"untrusted","REX_BLOCK":"not mine"},
        "exit":{"quick_exit_threshold_ms":0,"on_completion":null},
        "theme":{"foreground":"#abcdef","background":"001122","scheme":"dark","palette":["0=#aaaaaa"],"extra":"unused"},
        "path_prepend":["/one","/two"],"initial_input":"one\ntwo"})).unwrap();
    let pane = &valid.edit.panes[0];
    assert_eq!(pane.args, ["-c", "echo hello"]);
    assert_eq!(pane.command, "/bin/sh");
    assert!(pane.env.contains(&("COUNT".into(), "123".into())));
    assert!(pane.env.iter().all(|(k, v)| k != "TERM" && v != "not mine"));
    let start = pane.startup.as_deref().unwrap();
    assert_eq!(start.size, Some((121, 47)));
    assert_eq!(start.quick_exit_threshold_ms, 0);
    assert!(start.unset.iter().any(|k| k == "OLD") && start.unset.iter().any(|k| k == "DROP_ME"));
    assert_eq!(start.path_prepend, ["/one", "/two"]);
    let info = &valid.blocks[0];
    assert_eq!(info.cell, Some((10, 21)));
    assert_eq!(info.initial_input.as_deref(), Some("one\ntwo"));
    assert!(
        !serde_json::to_string(&valid.edit)
            .unwrap()
            .contains("one\\ntwo")
    );
    let theme = info.theme.as_ref().unwrap();
    assert_eq!(theme["foreground"], "#abcdef");
    assert!(theme.get("extra").is_none());
    for opts in [
        json!({"shell":"none","args":["ls"]}),
        json!({"args":["ls"],"command":["cat"]}),
        json!({"env":{"E":true}}),
        json!({"size":{"columns":0,"rows":33}}),
        json!({"size":{"columns":700,"rows":1001}}),
        json!({"theme":{"palette":["256=#445566"]}}),
        json!({"theme":{"cursor":"\u{1b}#000000"}}),
        json!({"theme":{"scheme":"blue"}}),
        json!({"exit":{"quick_exit_threshold_ms":-1}}),
        json!({"initial_input":"z".repeat(128*1024+1)}),
        json!({"path_prepend":[1]}),
        json!({"path_prepend":[""]}),
    ] {
        assert!(build(opts.clone()).is_err(), "{opts}")
    }
}

#[test]
fn walkthrough_steps_must_be_plain_and_can_be_cleared() {
    use mpx::rex::onboarding::Walkthrough;
    let mut v = Walkthrough::new(&json!({"step":"profile"})).unwrap();
    assert!(!v.set(&json!({"step":"profile"})).unwrap());
    assert!(v.set(&json!({"step":"editor"})).unwrap());
    for invalid in [json!({}), json!({"step":"bad\nstep"}), json!({"step":true})] {
        assert!(v.set(&invalid).is_err());
    }
    assert_eq!(
        serde_json::to_value(&v).unwrap(),
        json!({"generation":1,"step":"editor"})
    );
    v.set(&json!({"step":""})).unwrap();
    assert_eq!(serde_json::to_value(v).unwrap(), json!({"generation":2}));
}

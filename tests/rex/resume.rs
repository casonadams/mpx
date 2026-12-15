#[cfg(unix)]
use mpx::rex::resume::{Plan, Rule};
use mpx::rex::script::{Scripts, load_config};
use serde_json::json;
#[cfg(unix)]
use std::path::Path;

fn settings(code: &str) -> Scripts {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("init.lua");
    std::fs::write(&path, code).unwrap();
    load_config(Some(&path), 1).unwrap()
}

#[test]
fn settings_resolve_in_order_and_config_check_shows_which_rules_are_effective() {
    let cfg = settings(
        r#"
rex.set("resume.trust.claude.flags.--model","drop")
rex.set("resume.trust.claude.flags.--debug",false)
rex.set("resume.trust.codex",false)
rex.set("resume.trust.other",{command={"other","stop"}})
rex.set("resume.trust.other",{command={"other",rex.match.uuid{prefix="T-"}}})
rex.action{name="say",title="Say",args={count="integer",word="string?"},run=function() end}
"#,
    );
    let report = cfg.report();
    assert_eq!(report["diagnostics"], json!([]));
    assert_eq!(report["resume_rules_omitted"][0]["name"], "codex");
    let rules = report["resume_rules"].as_array().unwrap();
    assert_eq!(rules.len(), 8);
    let flags = &rules[0]["rule"]["flags"];
    assert_eq!(flags["--model"], json!({"1":"drop","values":1}));
    assert!(flags.get("--debug").is_none());
    let other = rules.iter().find(|i| i["name"] == "other").unwrap();
    assert_eq!(
        other["rule"]["command"][1],
        json!({"match":"uuid","prefix":"T-"})
    );
    let args = &report["actions"][0]["args"];
    assert_eq!(args["required"], json!(["count"]));
    assert_eq!(args["properties"]["word"]["type"], "string");
    let cfg = settings(
        r#"
rex.set("resume.defaults",false)
rex.set("resume.trust.claude.dir","~/code")
rex.set("resume.trust.mine",{command={"demo"},detect=true})
rex.set("resume.trust.codex",false)
"#,
    );
    assert_eq!(cfg.rules.len(), 1);
    assert_eq!(cfg.rules[0].name, "mine");
    assert_eq!(
        cfg.report()["resume_rules_omitted"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(cfg.report()["diagnostics"][0]["severity"], "warning");
}

#[test]
fn incomplete_or_ambiguous_rules_are_omitted_in_full() {
    let cfg = settings(
        r#"rex.set("resume.defaults",false)
rex.set("resume.trust.a",{command={"demo",rex.match.any}})
rex.set("resume.trust.b",{command={"demo"},unknown=true})
rex.set("resume.trust.c",{command={"demo"},flags={["-x"]={action="keep",values="sometimes"}}})
rex.set("resume.trust.d",{command={"demo"},run={"other"}})
rex.set("resume.trust.e",{command={"demo"},dir="not absolute"})
rex.set("resume.trust.f",{command={"demo"},detect="true"})
rex.set("resume.trust.g",{command={"demo"},env={SECRET="maybe"}})
rex.set("resume.trust.h",{command={"demo"},flags={["bad"]="keep"}})
rex.set("resume.trust.i",true)
rex.set("another.key",true)
rex.set("resume.defaults",5)
"#,
    );
    assert!(cfg.rules.is_empty());
    let report = cfg.report();
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 11);
    assert_eq!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["severity"] == "error")
            .count(),
        2
    );
}

#[cfg(unix)]
fn plan(rule: &Rule, command: &str, reported: Option<&str>) -> Option<Plan> {
    let words = |s: &str| {
        s.split_ascii_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    rule.plan(
        &words(command),
        reported.map(words).as_deref(),
        Path::new("/home/dev"),
        Path::new("/home/dev/code"),
    )
    .ok()
}

#[cfg(unix)]
#[test]
fn flags_come_from_the_live_invocation_and_must_match_known_arities() {
    let cfg = settings(
        r#"
rex.set("resume.defaults",false)
rex.set("resume.trust.editor",{
    command={{"edit","editor"},{"--session","-s"},rex.match.id},
    except={"start"},dir={"~/other","~/code"},
    flags={["--model"]={"keep",values=1},["--quiet"]="keep",["--check"]="refuse",
        ["--add"]={action="keep",values="many"},["--drop"]={"drop",values="optional"}}
})
"#,
    );
    let r = &cfg.rules[0];
    let hint = Some("edit -s id_12");
    let ok = plan(
        r,
        "edit --model=small --drop old --add a b --quiet -- task",
        hint,
    )
    .unwrap();
    assert_eq!(
        ok.argv,
        [
            "edit",
            "-s",
            "id_12",
            "--model=small",
            "--add",
            "a",
            "b",
            "--quiet"
        ]
    );
    let ok = plan(r, "edit -s id_12 --model large session", hint).unwrap();
    assert_eq!(ok.argv, ["edit", "-s", "id_12", "--model", "large"]);
    for bad in [
        "edit --model",
        "edit --check",
        "edit --other",
        "edit --quiet start",
        "other",
        "./edit",
    ] {
        assert!(plan(r, bad, hint).is_none(), "{bad}");
    }
    for bad in [
        "edit --session -x",
        "edit -s id --quiet",
        "edit -s id?",
        "editor -s",
        "editor -s ../other",
    ] {
        assert!(plan(r, "editor", Some(bad)).is_none(), "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn detection_matches_the_whole_command_and_keeps_paths_inside_the_configured_tree() {
    let cfg = settings(
        r#"
rex.set("resume.defaults",false)
rex.set("resume.trust.tool",{
    command={"edit",rex.match.under("~/code"),rex.match.name,rex.match.any},
    flags={["-d"]="drop",["-v"]="keep"},detect=true})
rex.set("resume.trust.worker",{command={"worker",rex.match.uuid{prefix="T-"}},run={"fixed","--start"},detect=true})
"#,
    );
    let edit = &cfg.rules[0];
    let good = plan(edit, "edit -v main.rs project/page -d news", None).unwrap();
    assert_eq!(good.argv, ["edit", "-v", "main.rs", "project/page", "news"]);
    for bad in [
        "edit ../work foo x",
        "edit /home/dev/code foo x",
        "edit main.rs .. x",
        "edit main.rs foo -h",
        "edit main.rs foo x extra",
        "edit -x main.rs foo x",
        "edit /outside foo x",
    ] {
        assert!(plan(edit, bad, None).is_none(), "{bad}");
    }
    let line = "worker T-12345678-1234-1234-1234-123456789abc";
    assert_eq!(
        plan(&cfg.rules[1], line, None).unwrap().argv,
        ["fixed", "--start"]
    );
    assert!(plan(&cfg.rules[1], line, Some(line)).is_none());
    assert!(plan(&cfg.rules[1], "worker T-wrong", None).is_none());
}

#[cfg(unix)]
#[test]
fn an_allowed_file_cannot_escape_through_a_retargeted_symlink() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let allowed = root.join("allowed");
    std::fs::create_dir(&allowed).unwrap();
    std::fs::write(allowed.join("output"), "ok").unwrap();
    std::fs::write(root.join("outside"), "private").unwrap();
    let link = allowed.join("view");
    symlink("output", &link).unwrap();
    let cfg = settings(
        r#"rex.set("resume.defaults",false)
rex.set("resume.trust.read",{command={"cat",rex.match.under("~/allowed")}})
"#,
    );
    let live = vec!["cat".to_string()];
    let report = vec!["cat".to_string(), link.to_str().unwrap().to_string()];
    let plan = cfg.rules[0]
        .plan(&live, Some(&report), &root, &root)
        .unwrap();
    assert!(plan.paths_valid());
    std::fs::remove_file(&link).unwrap();
    symlink("../outside", &link).unwrap();
    assert!(!plan.paths_valid());
}

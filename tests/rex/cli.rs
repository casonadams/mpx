use mpx::rex::cli::{Args, arguments, listing, options, resize_request};
use serde_json::json;
use std::time::Duration;

#[cfg(unix)]
#[tokio::test]
async fn ssh_socket_requires_an_explicit_valid_remote_socket() {
    use mpx::rex::remote::{Endpoint, SshSocket};

    for endpoint in [
        Endpoint::Local("/tmp/mpx-test".into()),
        Endpoint::Ssh("ssh://example.test".into()),
        Endpoint::Ssh("ssh://example.test/tmp/socket:injection".into()),
    ] {
        assert!(
            SshSocket::open(&endpoint, Duration::from_millis(100))
                .await
                .is_err()
        );
    }
}

fn v(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

#[test]
fn invocation_distinguishes_native_and_rex_grammars_and_keeps_program_arguments_literal() {
    for shell in ["mpx", "tmux"] {
        assert!(arguments(&v(&[shell, "new", "dev"])).is_none());
        assert!(arguments(&v(&[shell, "-s", "test", "ls"])).is_none());
    }
    for argv in [
        v(&["/opt/bin/rex", "new", "dev"]),
        v(&["mpx", "rex", "new", "dev"]),
    ] {
        assert_eq!(arguments(&argv).unwrap(), ["new", "dev"])
    }
    let a = Args::parse(&v(&[
        "-S",
        "studio",
        "run",
        "-s",
        "a",
        "--focus=false",
        "--env=A=1",
        "--env",
        "B=x=y",
        "--keep-open",
        "-c",
        "/tmp/my project",
        "--shell=none",
        "--",
        "echo",
        "--server",
        "local",
    ]))
    .unwrap();
    assert_eq!(a.required(0).unwrap(), "run");
    assert!(!a.enabled("focus"));
    assert_eq!(a.get("server"), Some("studio"));
    assert_eq!(
        options(&a).unwrap(),
        json!({"env":{"A":"1","B":"x=y"},"exit":{"on_completion":false},
        "cwd":"/tmp/my project","command":["echo","--server","local"],"shell":"none","login":false})
    );
    assert!(a.required(2).is_err());
    assert_eq!(Args::duration("3ms").unwrap(), Duration::from_millis(3));
    assert_eq!(Args::duration("0.5m").unwrap(), Duration::from_secs(30));
    assert_eq!(
        Args::parse(&v(&["--timeout", "0.5s"]))
            .unwrap()
            .timeout()
            .unwrap(),
        Duration::from_millis(500)
    );
    for bad in ["0s", "-1m", "2hms", "nan", "1e309"] {
        assert!(Args::duration(bad).is_err())
    }
    for bad in ["--json=invalid", "-s", "--nonsense"] {
        assert!(Args::parse(&v(&[bad])).is_err())
    }
    assert!(options(&Args::parse(&v(&["--shell=none"])).unwrap()).is_err());
}

#[test]
fn resizing_uses_the_closest_matching_divider_and_assigns_percent_to_the_target() {
    let view = json!({"session_id":"s","windows":[{"layers":[{"layout":{"split":{
        "direction":"horizontal","before":{"block_id":"a"},"after":{"split":{
            "direction":"vertical","before":{"block_id":"b"},"after":{"block_id":"c"} }} }}}]}]});
    let closest = resize_request(&view, "c", "23", None).unwrap();
    assert_eq!(
        closest,
        json!({"session_id":"s","direction":"vertical","before_block_id":"b","after_block_id":"c","ratio":0.77})
    );
    let outer = resize_request(&view, "c", "80", Some("horizontal")).unwrap();
    assert_eq!(outer["before_block_id"], "a");
    assert_eq!(outer["ratio"], 0.2);
    for bad in ["-1", "0", "100", ""] {
        assert!(resize_request(&view, "c", bad, None).is_err())
    }
    assert!(resize_request(&view, "missing", "40", None).is_err());
}

#[test]
fn listing_uses_full_ids_for_scripts_and_strips_controls_from_display_names() {
    let listing = |kind: &str, result: &serde_json::Value, args: &Args| {
        listing(kind, result, args, time::OffsetDateTime::UNIX_EPOCH)
    };
    let list = json!({"sessions":[{"session_id":"session:987654321","label":"\u{1b}[mdev\n"}]});
    assert_eq!(
        listing("session", &list, &Args::parse(&v(&["-q"])).unwrap()).unwrap(),
        "session:987654321\n"
    );
    assert_eq!(
        listing(
            "session",
            &list,
            &Args::parse(&v(&["--short", "-q"])).unwrap()
        )
        .unwrap(),
        "session:987654321\n"
    );
    let text = listing("session", &list, &Args::default()).unwrap();
    assert!(!text.contains('\x1b'));
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains("[mdev") && text.contains("654321"));
    let ws = json!({"active_window_id":"w","windows":[{"window_id":"w","label":"one","layers":[{"blocks":[{},{}]}]}]});
    let text = listing("window", &ws, &Args::default()).unwrap();
    assert!(text.contains("2") && text.contains('*'));
    assert_eq!(
        listing("client", &json!({"clients":[]}), &Args::default()).unwrap(),
        "LABEL  CLIENT  KIND  PRINCIPAL  AGE  ID\n"
    );
}

#[test]
fn command_help_is_specific_to_the_resource_and_rejects_unsafe_typos() {
    let help = |words: &[&str]| mpx::rex::cli::usage(&Args::parse(&v(words)).unwrap());
    let root = help(&["help"]).unwrap().unwrap();
    for removed in ["gui", "tui"] {
        assert!(
            !root
                .lines()
                .any(|line| line.split_whitespace().next() == Some(removed))
        );
        assert!(help(&[removed]).is_err());
    }
    let block = help(&["block"]).unwrap().unwrap();
    assert!(block.contains("stream") && block.contains("send-key"));
    assert!(!block.contains("server start"));
    let key = help(&["block", "send-key", "--help"]).unwrap().unwrap();
    assert!(key.contains("block send-key") && key.contains("--action"));
    let run = help(&["-S", "unreachable", "help", "run"])
        .unwrap()
        .unwrap();
    assert!(run.contains("--split") && run.contains("--wait") && run.contains("--shell"));
    assert!(
        help(&["server", "run", "-h"])
            .unwrap()
            .unwrap()
            .contains("--no-fs")
    );
    for cmd in [
        &["block", "list"][..],
        &["api", "ls"],
        &["hosts"],
        &["list"],
    ] {
        assert!(help(cmd).unwrap().is_none());
    }
    for cmd in [
        &["server", "stop", "wrong-host"][..],
        &["serve"],
        &["session", "del"],
    ] {
        assert!(help(cmd).is_err());
    }
}

#[test]
fn grouped_flags_terminator_and_compound_timeouts_follow_the_selected_command() {
    let flags = Args::parse(&v(&["-Sdev", "block", "ls", "-Aq", "-vv"])).unwrap();
    assert!(flags.flag("quiet") && flags.flag("all"));
    assert_eq!(flags.get("server"), Some("dev"));
    let a = Args::parse(&v(&["send", "-b=id", "-sworkspace", "--", "--server=a"])).unwrap();
    assert_eq!(a.word(1), "--server=a");
    assert_eq!(a.get("block"), Some("id"));
    assert_eq!(a.get("session"), Some("workspace"));
    assert!(a.command.is_empty());
    let args = v(&["mpx", "-Sbuild", "session", "new", "--", "echo", "-q"]);
    let a = Args::parse(arguments(&args).unwrap()).unwrap();
    assert_eq!(a.command, ["echo", "-q"]);
    assert!(!a.flag("quiet"));
    assert_eq!(
        Args::duration("1h1m2.5s").unwrap(),
        Duration::from_millis(3662500)
    );
    assert_eq!(
        Args::duration("50us250ns").unwrap(),
        Duration::from_nanos(50250)
    );
    for value in ["1m-2s", "0", "1.3.5s", "1m2", "5000000h", "h"] {
        assert!(Args::duration(value).is_err(), "{value}");
    }
    for arg in ["-z", "-Aé", "--quiet=2"] {
        assert!(Args::parse(&v(&[arg])).is_err(), "{arg}");
    }
}

#[test]
fn build_provenance_preserves_release_fields_and_omits_unknowns() {
    use mpx::rex::build_info;
    let release = build_info(Some("db12ac004"), Some("978307200"), Some("false"));
    assert_eq!(release["commit"], "db12ac004");
    assert_eq!(release["dirty"], false);
    assert_eq!(release["built_at"], "2001-01-01T00:00:00Z");
    let local = build_info(Some("unversioned"), Some("unknown"), Some("true"));
    assert!(
        local.get("commit").is_none()
            && local.get("dirty").is_none()
            && local.get("built_at").is_none()
    );
    assert_eq!(release["api_revision"], local["api_revision"]);
}

#[test]
fn reports_keep_client_identity_age_and_context_without_terminal_actions() {
    use mpx::rex::cli::inspection;
    let now = time::OffsetDateTime::UNIX_EPOCH;
    let peer = json!({"client_id":"client:12345678",
        "info":{"name":"mobile","kind":"app","label":"phone\u{1b}]52;clipboard\u{7}","version":"1","platform":"ios"},
        "principal":{"display":"uid 200","transport":"unix"},
        "session_ids":["session:abcdef123456"],
        "connection_state":"connected","connected_at":"1969-12-31T23:58:00Z"});
    let detail = inspection("client", &json!({"client":peer}), now).unwrap();
    assert!(
        detail.contains("2m ago")
            && detail.contains("…123456")
            && detail.contains("client:12345678")
    );
    assert!(!detail.contains('\x1b') && !detail.contains('\x07'));
    let peers = json!({"current_client_id":peer["client_id"],"clients":[peer]});
    let listing = listing("client", &peers, &Args::default(), now).unwrap();
    assert!(listing.contains("uid 200 over unix (you)") && listing.contains("mobile 1"));
    assert!(listing.ends_with("345678\n"));
    let v = json!({"window_id":"w","session_id":"s","active":true,"focused_block_id":"b",
        "layers":[{"blocks":[{"block_id":"a","label":"text"}]},{"blocks":[{"block_id":"b","label":"popup"}]}]});
    let w = inspection("window", &v, now).unwrap();
    assert!(w.contains("blocks: 2") && w.contains("active: true"));
    assert!(w.lines().last().unwrap().ends_with("true"));
    let s = inspection(
        "session",
        &json!({"session_id":"s","clients":[peer],"windows":[v],"active_window_id":"w"}),
        now,
    )
    .unwrap();
    assert!(s.contains("active-window: w") && s.contains("uid 200 over unix  2m ago"));
    let b = inspection(
        "block",
        &json!({"block":{"block_id":"b","placement":"placed"},"api":{
        "methods":{"write":{"description":"send\ntext"}},"events":{"done":{}}}}),
        now,
    )
    .unwrap();
    assert!(b.contains("methods: 1\nevents: 1") && b.contains("sendtext") && b.ends_with("done\n"));
}

#[test]
fn unknown_daemon_targets_are_distinct_from_invalid_requests() {
    let missing = mpx::rex::Error::from(String::from("pane not found"));
    let invalid = mpx::rex::Error::from(String::from("invalid pane dimensions"));
    assert_eq!((missing.status, invalid.status), (404, 400));
    assert_eq!(missing.message, "pane not found");
}

#[test]
fn command_options_are_limited_to_their_resource_and_inspect_uses_a_positional_id() {
    use mpx::rex::cli::usage;
    for invalid in [
        "ls extra",
        "window ls unexpected",
        "api list extra",
        "version extra",
        "capture --json",
        "send --json ok",
        "api call --json server.status",
        "session inspect -s dev",
        "window inspect -s dev -w editor",
        "block inspect -b project",
        "session ls -A",
        "session ls --all",
        "client ls -A",
        "events -A",
        "split --direction horizontal",
        "api list -q --json",
        "ls --json=false -q",
        "client ls -q --json=false",
        "window close",
        "block call",
        "cp only-source",
        "ls --color=rainbow",
    ] {
        let words = invalid.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(
            Args::parse(&words).and_then(|a| usage(&a)).is_err(),
            "{invalid}"
        );
    }
    for valid in [
        "window inspect editor -s dev",
        "block inspect editor -w main -s dev",
        "ls -q --short=0",
        "api list --json=1",
        "client ls --all -s dev",
        "window ls -A -s dev",
        "split --split right -- echo --json",
        "block send -b target -- --json",
        "run --split=left --focus=F -- sleep 1",
    ] {
        let words = valid.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(
            Args::parse(&words)
                .and_then(|a| usage(&a))
                .is_ok_and(|v| v.is_none()),
            "{valid}"
        );
    }
    let help = |kind: &str| {
        usage(&Args::parse(&v(&[kind, "inspect", "--help"])).unwrap())
            .unwrap()
            .unwrap()
    };
    assert!(!help("session").contains("-s,"));
    assert!(help("window").contains("-s,"));
    assert!(!help("window").contains("-w,"));
    assert!(help("block").contains("-w,"));
    assert!(!help("block").contains("-b,"));
}

#[test]
fn rex_boolean_spellings_keep_false_distinct_from_an_omitted_or_enabled_flag() {
    for false_value in ["0", "f", "F", "false", "False", "FALSE"] {
        let arg = Args::parse(&v(&["ls", &format!("--short={false_value}")])).unwrap();
        assert!(!arg.enabled("short"));
    }
    for true_value in ["1", "t", "T", "true", "True", "TRUE"] {
        let arg = Args::parse(&v(&["ls", &format!("--quiet={true_value}")])).unwrap();
        assert!(arg.flag("quiet"));
    }
}

#[test]
fn rex_duration_flags_reject_missing_units_and_preserve_nanoseconds_at_the_limit() {
    let parse = |s: &str| Args::parse(&v(&["ls", "--timeout", s]));
    for invalid in [
        "",
        "23",
        "garbage",
        "1s2",
        "15day",
        ".s",
        "4..2s",
        "9223372036854775808ns",
        "99999999999999999999999h",
    ] {
        let e = parse(invalid).unwrap_err();
        assert!(e.message.contains("--timeout"), "{invalid}");
    }
    for immediate in [
        "0",
        "-1s",
        "+0s",
        "0.99ns",
        ".9ns.9ns",
        "-9223372036854775808ns",
    ] {
        assert_eq!(
            parse(immediate).unwrap().timeout().unwrap_err().code,
            "server_unavailable"
        );
    }
    assert_eq!(
        parse("2562047h47m16.854775807s")
            .unwrap()
            .timeout()
            .unwrap(),
        Duration::from_nanos(i64::MAX as u64)
    );
    assert_eq!(
        parse("1µs1μs").unwrap().timeout().unwrap(),
        Duration::from_micros(2)
    );
    assert_eq!(
        parse(".00000000199999999999s").unwrap().timeout().unwrap(),
        Duration::from_nanos(1)
    );
    assert!(Args::parse(&v(&["wait", "--for=5", "job"])).is_err());
}

#[test]
fn diagnostics_preserve_short_flags_and_distinguish_missing_from_extra_operands() {
    let issue = |args: &[&str]| {
        Args::parse(&v(args))
            .and_then(|a| mpx::rex::cli::usage(&a))
            .unwrap_err()
            .message
    };
    for (args, reason) in [
        (
            &["session", "inspect", "-s", "dev"][..],
            "unknown shorthand flag: 's' in -s",
        ),
        (
            &["session", "inspect", "--session=dev"],
            "unknown flag: --session",
        ),
        (&["client", "ls", "-A"], "unknown shorthand flag: 'A' in -A"),
        (&["ls", "--timeout"], "flag needs an argument: --timeout"),
        (&["ls", "-S"], "flag needs an argument: 'S' in -S"),
        (
            &["block", "send-key"],
            "requires at least 1 arg(s), only received 0",
        ),
        (&["swap"], "accepts 2 arg(s), received 0"),
        (
            &["session", "rename"],
            "accepts between 1 and 2 arg(s), received 0",
        ),
        (&["send", "a", "b"], "accepts at most 1 arg(s), received 2"),
        (
            &["window", "ls", "args"],
            "unknown command \"args\" for \"rex window ls\"",
        ),
        (
            &["session", "???"],
            "unknown command \"???\" for \"rex session\"",
        ),
    ] {
        assert_eq!(issue(args), reason);
    }
    assert!(!issue(&["ls", "--\x1b[31mred"]).contains('\x1b'));
}

#[test]
fn automatic_desktop_restart_requires_a_detached_server_using_default_options() {
    let mut command = v(&["server", "run", "--listen", "unix:///tmp/preview"]);
    assert!(!Args::parse(&command).unwrap().desktop_restartable(false));
    command.push("--detached-log".into());
    let args = Args::parse(&command).unwrap();
    assert!(args.desktop_restartable(false));
    assert!(!args.desktop_restartable(true));
    for option in [
        "--config=/opt/example.lua",
        "--state-dir=/custom",
        "--max-sessions=2",
        "--no-fs",
        "--restore=false",
        "--extra-listen=unix:///tmp/other",
    ] {
        let mut custom = command.clone();
        custom.push(option.into());
        assert!(
            !Args::parse(&custom).unwrap().desktop_restartable(false),
            "{option}"
        );
    }
}

#[test]
fn restarting_checks_the_saved_host_before_replacing_the_server() {
    use mpx::rex::remote::Endpoint;
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rex");
    let ep = Endpoint::Local(tmp.path().join("server").to_string_lossy().into_owned());
    let args = Args::parse(&v(&[
        "server",
        "run",
        "--state-dir",
        tmp.path().to_str().unwrap(),
    ]))
    .unwrap();
    let id = "00000000-0000-0000-0000-000000000000";
    assert!(args.restart_ready(&ep, id, false).is_err());
    fs::create_dir(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(path.join("host-id"), [0; 16]).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path.join("host-id"), fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(args.restart_ready(&ep, id, false).unwrap());
    assert!(args.restart_ready(&ep, id, true).unwrap());
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path.join("sessions.lock"))
        .unwrap();
    lock.lock().unwrap();
    assert!(!args.restart_ready(&ep, id, true).unwrap());
    assert!(args.restart_ready(&ep, "other", false).is_err());
    assert!(
        args.restart_ready(&Endpoint::Ssh("ssh://remote".into()), id, false)
            .is_err()
    );
}

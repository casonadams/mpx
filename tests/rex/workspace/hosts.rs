use super::*;

#[test]
fn a_replacement_session_or_server_with_the_same_label_cannot_take_input() {
    let r = reply();
    let b = Board::bootstrap(&r, None).unwrap();
    assert_eq!(
        b.identity,
        Identity {
            host: "studio".into(),
            instance: "one".into(),
            session: "session:A".into()
        }
    );
    assert_eq!(b.selected().unwrap().label, "dev");
    assert_eq!(b.focused().unwrap().owner.as_deref(), Some("client:B"));
    assert_eq!(
        b.dividers[0],
        Divider {
            layer: None,
            id: "split:A".into(),
            before: "block:A".into(),
            after: "block:B".into(),
            focused_before: Some(false),
            horizontal: true,
            rect: [0., 0., 1., 1.],
            ratio: 0.6
        }
    );
    assert_eq!(
        b.panes[0],
        Pane {
            display: None,
            rect: [0., 0., 0.6, 1.],
            item: Item {
                id: "block:A".into(),
                label: "notes".into()
            },
            focused: false,
            layer: None,
            owner: None
        }
    );
    for path in [
        "/server_status/host_id",
        "/server_status/instance_id",
        "/selected_session/view/session_id",
    ] {
        let mut next = r.clone();
        *next.pointer_mut(path).unwrap() = json!("replacement");
        assert!(Board::bootstrap(&next, Some(&b.identity)).is_err())
    }
    let mut next = r.clone();
    next["selected_session"]["view"]["label"] = json!("renamed");
    let fresh = Board::bootstrap(&next, Some(&b.identity)).unwrap();
    assert_eq!(fresh.selected().unwrap().label, "renamed");
}

#[test]
fn host_picker_filters_sessions_and_edits_profiles_without_running_text() {
    let mut a = app();
    assert!(matches!(prefix(&mut a, 's'), Action::Discover));
    key(&mut a, K::Char('/'));
    for c in "STUDIO".chars() {
        key(&mut a, K::Char(c));
    }
    assert!(a.choices().iter().all(|c| c.peer == "studio"));
    key(&mut a, K::Down);
    assert!(
        matches!(key(&mut a,K::Enter),Action::Select(c) if c.peer=="studio"&&c.session.as_deref()==Some("session:A"))
    );
    key(&mut a, K::Char('a'));
    a.event(Event::Paste("lab = user@host:2222".into()));
    assert!(
        matches!(key(&mut a,K::Enter),Action::Save(None,p) if p.endpoints==["ssh://user@host:2222"])
    );
    key(&mut a, K::Char('e'));
    assert!(a.text.contains("studio"));
    assert!(matches!(key(&mut a,K::Enter),Action::Save(Some(old),_) if old=="studio"));
    key(&mut a, K::Char('x'));
    assert!(matches!(key(&mut a,K::Char('y')),Action::Forget(s) if s=="studio"));
    key(&mut a, K::Char('n'));
    key(&mut a, K::Char('B'));
    assert!(matches!(key(&mut a,K::Enter),Action::Send(h,Command::New(n)) if h=="studio"&&n=="B"));
}

#[test]
fn browsing_reconnects_and_saved_forwards_are_read_only_until_selected() {
    use mpx::rex::{hosts::Profile, remote::Endpoint, workspace::Connect};
    let ssh = Endpoint::Ssh("ssh://me@lab".into());
    let socket = Endpoint::Local("/tmp/forwarded".into());
    assert!(!Connect::for_host("lab", vec![socket.clone()], None, true).autostart);
    assert!(Connect::for_host("Local", vec![socket], None, true).autostart);
    assert!(!Connect::for_host("lab", vec![ssh.clone()], None, false).autostart);
    let id = Board::bootstrap(&reply(), None).unwrap().identity;
    let reconnect = Connect::for_host("lab", vec![ssh], Some(&id), true);
    assert!(!reconnect.autostart && reconnect.pin == Some(id));
    let mut profiles =
        Profiles::parse(br#"{"hosts":[{"label":"lab","endpoints":["me@lab"],"icon":"server"}]}"#)
            .unwrap();
    profiles
        .save(
            Some("lab"),
            Profile::from_fields("build", "me@build, me@lab").unwrap(),
        )
        .unwrap();
    assert!(profiles.get("lab").is_err());
    let build = profiles.get("build").unwrap();
    assert_eq!(build.icon, "server");
    assert_eq!(build.endpoints, ["ssh://me@build", "ssh://me@lab"]);
}

#[test]
fn an_account_host_is_read_only_for_this_launch_and_never_shadows_device_hosts() {
    use mpx::rex::{cli::Args, hosts::Profile, remote::Endpoint, workspace::Launch};
    let args = Args::desktop(
        [
            "-NSDocumentRevisionsDebugMode",
            "YES",
            "-S",
            "orion",
            "--mpx-account-endpoint=ssh://dev@first",
            "--mpx-account-endpoint=ssh://dev@second",
            "--session=dev tools",
            "--autostart=false",
        ]
        .map(String::from),
    )
    .unwrap();
    let local = Endpoint::Local("local".into());
    let mut launch = Launch::new(&args, local.clone(), None, true).unwrap();
    let mut profiles = Profiles::default();
    launch.use_account(&mut profiles, &args).unwrap();
    assert_eq!(launch.session.as_deref(), Some("dev tools"));
    assert!(!launch.autostart);
    assert_eq!(launch.host, "Rex / orion");
    assert_eq!(
        launch.resolve(&profiles, &launch.host).unwrap().1,
        [
            Endpoint::Ssh("ssh://dev@first".into()),
            Endpoint::Ssh("ssh://dev@second".into())
        ]
    );
    assert_eq!(json!(profiles), json!({"hosts":[]}));
    let mut app = App::new(&Default::default(), profiles, (90, 25)).unwrap();
    app.index = app
        .choices()
        .iter()
        .position(|c| c.peer == launch.host)
        .unwrap();
    let mut terminal = mpx::vt::VtScreen::live(90, 25);
    for c in ['e', 'x'] {
        key(&mut app, K::Char(c));
        assert_eq!(app.mode, Mode::Picker);
        terminal.feed(&app.frame().unwrap());
        assert!(terminal.snapshot().contains("Only saved device hosts"));
    }
    let mut profiles = Profiles::default();
    profiles
        .put(None, Profile::from_fields("Orion", "device").unwrap())
        .unwrap();
    let mut launch = Launch::new(&args, local, None, true).unwrap();
    launch.use_account(&mut profiles, &args).unwrap();
    assert_eq!(
        launch.resolve(&profiles, &launch.host).unwrap(),
        ("Orion".into(), vec![Endpoint::Ssh("ssh://device".into())])
    );
    assert!(profiles.account.is_none());
    assert!(Args::desktop(["--mpx-account-endpoint=ssh://--bad".to_owned()]).is_err());
}

#[test]
fn both_clients_select_explicit_hosts_and_never_label_a_remote_override_as_local() {
    use mpx::rex::{cli::Args, hosts::Profile, remote::Endpoint, workspace::Launch};
    let local = Endpoint::Local("my-pipe".into());
    let mut profiles = Profiles::default();
    profiles
        .put(
            None,
            Profile::new("Builder", &["dev@build".into()], "").unwrap(),
        )
        .unwrap();
    let args = Args::parse(&["tui".into(), "-s".into(), "work".into()]).unwrap();
    let launch = Launch::new(&args, local.clone(), Some("builder"), false).unwrap();
    assert_eq!(
        launch.resolve(&profiles, &launch.host).unwrap(),
        (
            "Builder".into(),
            vec![Endpoint::Ssh("ssh://dev@build".into())]
        )
    );
    assert_eq!(
        launch.resolve(&profiles, "local").unwrap(),
        ("Local".into(), vec![local.clone()])
    );
    assert!(!launch.autostart);
    assert_eq!(launch.session.as_deref(), Some("work"));
    let args = Args::parse(&[
        "gui".into(),
        "--server=alice@server:2200".into(),
        "work".into(),
        "--autostart=true".into(),
    ])
    .unwrap();
    let launch = Launch::new(&args, local, Some("builder"), false).unwrap();
    assert!(launch.autostart);
    assert_eq!(launch.session.as_deref(), Some("work"));
    assert_eq!(
        launch.resolve(&profiles, &launch.host).unwrap().0,
        "ssh://alice@server:2200"
    );
    assert!(launch.resolve(&profiles, "unknown").is_err());
    assert!(launch.resolve(&profiles, "ssh://root@host:0").is_err());
}

#[cfg(unix)]
#[test]
fn a_local_socket_override_is_used_by_default_and_yields_to_an_explicit_server() {
    use mpx::rex::{cli::Args, remote::Endpoint, workspace::Launch};
    let local = Endpoint::Local("/tmp/mpx/control".into());
    let args = Args::parse(&["gui".into()]).unwrap();
    let override_path = Some("unix:///tmp/other");
    let launch = Launch::new(&args, local.clone(), override_path, true).unwrap();
    assert_eq!(launch.local, Endpoint::Local("/tmp/other".into()));
    let args = Args::parse(&["tui".into(), "-S".into(), "Local".into()]).unwrap();
    assert_eq!(
        Launch::new(&args, local.clone(), override_path, true)
            .unwrap()
            .local,
        local
    );
}

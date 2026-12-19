use super::*;
use mpx::rex::hosts::Profiles;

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
fn explicit_hosts_never_label_a_remote_override_as_local() {
    use mpx::rex::{cli::Args, hosts::Profile, remote::Endpoint, workspace::Launch};
    let local = Endpoint::Local("my-pipe".into());
    let mut profiles = Profiles::default();
    profiles
        .put(
            None,
            Profile::new("Builder", &["dev@build".into()], "").unwrap(),
        )
        .unwrap();
    let args = Args::parse(&["ls".into(), "-s".into(), "work".into()]).unwrap();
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
        "ls".into(),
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
    let args = Args::parse(&["ls".into()]).unwrap();
    let override_path = Some("unix:///tmp/other");
    let launch = Launch::new(&args, local.clone(), override_path, true).unwrap();
    assert_eq!(launch.local, Endpoint::Local("/tmp/other".into()));
    let args = Args::parse(&["ls".into(), "-S".into(), "Local".into()]).unwrap();
    assert_eq!(
        Launch::new(&args, local.clone(), override_path, true)
            .unwrap()
            .local,
        local
    );
}

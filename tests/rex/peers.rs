use mpx::rex::{
    hosts::{Profile, Profiles},
    remote::{Endpoint, ssh_args},
};

#[cfg(unix)]
#[test]
fn phone_setup_only_shares_a_local_socket_advertised_by_the_server() {
    let status = serde_json::json!({"listeners":[
        {"endpoint":"unix:///tmp/run/primary"},
        {"endpoint":"unix:///tmp/run/second"},
    ]});
    let local = Endpoint::Local("/tmp/run/second".into());
    assert!(local.is_local_listener(&status));
    assert!(!local.is_local_listener(&serde_json::json!({})));
    assert!(!Endpoint::Local("/tmp/tunnel".into()).is_local_listener(&status));
    assert!(!Endpoint::Ssh("ssh://somewhere/tmp/run/second".into()).is_local_listener(&status));
}

#[cfg(unix)]
#[test]
fn connection_addresses_omit_missing_networks_and_do_not_reshare_a_remote_socket() {
    let local = Endpoint::Local("/tmp/run/control".into());
    let addresses = local.connection_addresses("", &[]);
    assert_eq!(
        addresses
            .iter()
            .map(|address| address.uri.as_str())
            .collect::<Vec<_>>(),
        ["unix:///tmp/run/control"]
    );
    let remote = Endpoint::Ssh("ssh://user@host/tmp/run/control".into());
    assert!(
        remote
            .connection_addresses("dev@studio.local", &["100.101.102.103".parse().unwrap()])
            .is_empty()
    );
}

#[test]
fn phone_addresses_pin_the_socket_even_with_a_different_ssh_login_path() {
    let socket = Endpoint::Local("/run/user/1000/mpx/rex/control".into());
    for (login, authority) in [
        ("alice@studio.local", "alice@studio.local"),
        (" ssh://alice@host:2222 ", "alice@host:2222"),
        ("alice@[2001:db8::1]:22", "alice@[2001:db8::1]:22"),
    ] {
        let uri = socket.phone_address(login).unwrap();
        assert_eq!(
            uri,
            format!("ssh://{authority}/run/user/1000/mpx/rex/control")
        );
        let args = ssh_args(&uri, false).unwrap();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-S", "unix:///run/user/1000/mpx/rex/control"])
        );
    }
    for invalid in [
        "",
        "https://host",
        "user:secret@host",
        "host:0",
        "host/wrong",
        "user@",
    ] {
        assert!(socket.phone_address(invalid).is_err(), "{invalid}");
    }
    for invalid in [
        "relative",
        "/tmp/not portable",
        "/tmp/../other",
        "/tmp/a\nb",
        r"\\.\pipe\mpx",
    ] {
        assert!(
            Endpoint::Local(invalid.into())
                .phone_address("host")
                .is_err()
        );
    }
    assert!(
        Endpoint::Ssh("ssh://build".into())
            .phone_address("local")
            .is_err()
    );
}

#[test]
fn ssh_is_key_only_never_forwards_and_keeps_the_destination_out_of_the_remote_command() {
    let args = ssh_args("ssh://builder@[::1]:2202/tmp/user/control", false).unwrap();
    for flag in [
        "-T",
        "-x",
        "-oBatchMode=yes",
        "-oStrictHostKeyChecking=yes",
        "-oClearAllForwardings=yes",
        "-oForwardAgent=no",
        "-oPermitLocalCommand=no",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag}");
    }
    let pos = args.iter().position(|v| v == "--").unwrap();
    assert_eq!(
        args[pos + 1..],
        [
            "ssh://builder@[::1]:2202",
            "rex",
            "-S",
            "unix:///tmp/user/control",
            "--autostart=false",
            "__internal",
            "dial-stdio"
        ]
    );
    for host in [
        "ssh://",
        "ssh://-L",
        "ssh://u@-o",
        "ssh://u@host:0",
        "ssh://host:65536",
        "ssh://a;other",
        "ssh://two hosts",
        "ssh://host/$(echo)",
        "ssh://host/tmp/a\nb",
        "ssh://host/tmp/ab'",
        "ssh://user@u@host",
        "ssh://[abc]",
        "ssh://host]",
        "ssh://a[host",
        "ssh://[user]@host",
        "https://host",
    ] {
        assert!(Endpoint::parse(host).is_err(), "{host}")
    }
}

#[test]
fn ssh_profiles_reject_embedded_credentials_before_saving_or_dialing() {
    for address in [
        "dev:sample-secret@builder",
        "ssh://dev:sample-secret@[::1]:2222",
    ] {
        let error = Profile::from_fields("Build", address).unwrap_err();
        assert_eq!(error.code, "bad_request");
        assert!(!error.message.contains("sample-secret"));
        assert!(Endpoint::direct(address).is_err());
    }
}

#[test]
fn hosts_are_reloaded_renamed_and_removed_without_probing_endpoints() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("saved/hosts.json");
    let host = Profile::new("Studio", &["user@work:22".into(), "spare".into()], "").unwrap();
    let hosts = Profiles::change(&path, |s| {
        let overlapping = Profiles::change(&path, |other| other.put(None, host.clone()));
        assert_eq!(overlapping.unwrap_err().code, "conflict");
        s.put(None, host.clone())
    })
    .unwrap();
    assert_eq!(
        hosts.endpoints("studio").unwrap(),
        vec![
            Endpoint::Ssh("ssh://user@work:22".into()),
            Endpoint::Ssh("ssh://spare".into())
        ]
    );
    assert!(Profiles::change(&path, |s| s.put(None, host.clone())).is_err());
    let mut renamed = host.clone();
    renamed.label = "Build".into();
    Profiles::change(&path, |s| s.put(Some("STUDIO"), renamed.clone())).unwrap();
    assert_eq!(
        Profiles::read(&path).unwrap().get("build").unwrap(),
        &renamed
    );
    Profiles::change(&path, |s| s.remove("build")).unwrap();
    assert!(Profiles::read(&path).unwrap().hosts.is_empty());
    for label in ["", "Local", "user@host", "-S", "a/b", "a\nb"] {
        assert!(Profile::new(label, &["host".into()], "").is_err())
    }
}

#[test]
fn ssh_diagnostics_distinguish_recovery_steps_without_displaying_remote_text() {
    use mpx::rex::remote::ssh_diagnostic;
    for (message, hint) in [
        ("REMOTE HOST IDENTIFICATION HAS CHANGED!", "changed"),
        ("Host key verification failed", "enroll"),
        ("Permission denied (publickey)", "authentication"),
        ("connect: Connection refused", "unreachable"),
        ("sh: rex: command not found", "PATH"),
        ("rex server is not running", "start"),
        ("unexpected error", "handshake"),
    ] {
        let dirty = format!("\x1b]52;c;private\x07{message}");
        let shown = ssh_diagnostic(dirty.as_bytes());
        assert!(shown.contains(hint), "{shown}");
        assert!(!shown.contains("private") && !shown.contains(char::is_control));
    }
    let mut prefix = vec![b'x'; 8192];
    prefix.extend_from_slice(b"permission denied");
    assert!(ssh_diagnostic(&prefix).contains("handshake"));
}

#[cfg(unix)]
#[test]
fn a_device_agent_stays_local_to_the_ssh_child_and_never_enters_addresses() {
    use mpx::rex::remote::AgentSocket;
    use std::ffi::OsStr;
    let path = "/tmp/Local Key Agent/ssh %h $USER";
    let socket = AgentSocket::parse(path).unwrap();
    let cmd = socket.client();
    let local = cmd.as_std();
    assert!(
        local
            .get_envs()
            .any(|(k, v)| k == "SSH_AUTH_SOCK" && v == Some(OsStr::new(path)))
    );
    assert!(!local.get_args().any(|a| a.to_string_lossy().contains(path)));
    let mut routes = [
        Endpoint::parse("ssh://one@build:2222").unwrap(),
        Endpoint::Local("/tmp/control".into()),
    ];
    socket.apply(&mut routes);
    assert_eq!(routes[0].uri(), "ssh://one@build:2222");
    assert!(!format!("{routes:?}").contains("Local Key Agent"));
    assert!(routes[0].is_ssh());
    assert!(!routes[1].is_ssh());
    assert_eq!(routes[1].uri(), "unix:///tmp/control");
    assert_eq!(
        Endpoint::parse(&routes[0].uri()).unwrap(),
        Endpoint::Ssh("ssh://one@build:2222".into())
    );
    let old = routes.clone();
    AgentSocket::parse("/tmp/other").unwrap().apply(&mut routes);
    assert_ne!(
        routes[0], old[0],
        "a different agent cannot reuse the previous connection credentials"
    );
    assert_eq!(routes[1], old[1]);
    for invalid in ["", "my/socket", "/tmp/\n-ocommand", "/tmp/a\0b"] {
        assert!(AgentSocket::parse(invalid).is_err());
    }
}

use mpx::rex::{
    hosts::{Profile, Profiles},
    remote::{Endpoint, ssh_args},
};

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

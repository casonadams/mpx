use super::{fixture::*, *};
use serde_json::json;

fn local() -> Board {
    Board {
        local_listener: Some(Endpoint::Local("memory".into())),
        ..board()
    }
}

fn settings(w: &mut Workspace) -> Result<(), String> {
    w.app.press("Settings")?;
    w.app.type_text("Search settings", "startup command")?;
    w.app.wait_for_within("Save local defaults", WAIT)
}

#[test]
fn local_startup_passes_literal_arguments_and_only_new_sessions_set_a_folder() -> Result<(), String>
{
    let mut w = Workspace::with(local())?;
    settings(&mut w)?;
    w.app.type_text("Default folder", "/tmp/one two")?;
    w.app
        .type_text("Startup command", "/bin/sh -i 'a b' '$HOME'")?;
    w.app.press("Save local defaults")?;
    w.app
        .wait_for_within("Saved for new local terminals.", WAIT)?;
    w.app.press("Done")?;

    let expected = json!(["/bin/sh", "-i", "a b", "$HOME"]);
    w.app.press_key(platform("cmd+n", "ctrl+shift+n"))?;
    w.app.type_text("Session name", "book")?;
    w.app.press("Create session")?;
    assert!(w.drain().iter().any(|c| matches!(c, Command::NewLocal{label,options}
        if label == "book" && options["command"] == expected && options["cwd"] == "/tmp/one two" && options["shell"] == "none")));
    w.app.press_key(platform("cmd+t", "ctrl+shift+t"))?;
    let window = w.request("session.new_window");
    assert_eq!(
        window["layout"]["block"]["options"],
        json!({"shell":"none","command":expected})
    );

    let mut reopened = Workspace::at(local(), w.dir)?;
    reopened.app.press_key(platform("cmd+d", "ctrl+shift+d"))?;
    assert_eq!(
        reopened.request("session.new_split")["layout"]["block"]["options"]["command"],
        expected
    );
    settings(&mut reopened)?;
    reopened.app.press("Use server defaults")?;
    reopened.app.press("Done")?;
    reopened.app.press_key(platform("cmd+t", "ctrl+shift+t"))?;
    assert_eq!(
        reopened.request("session.new_window")["layout"]["block"]["options"],
        json!({})
    );
    Ok(())
}

#[test]
fn tunneled_or_remote_targets_never_receive_this_devices_startup_options() -> Result<(), String> {
    for endpoint in [None, Some(Endpoint::Local("other".into()))] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("startup.json"),
            r#"{"folder":"/private","command":"/private/bin/shell --personal"}"#,
        )
        .unwrap();
        let mut w = Workspace::at(
            Board {
                local_listener: endpoint,
                ..board()
            },
            dir,
        )?;
        w.app.press_key(platform("cmd+d", "ctrl+shift+d"))?;
        assert_eq!(
            w.request("session.new_split")["layout"]["block"]["options"],
            json!({})
        );
        w.app.press_key(platform("cmd+n", "ctrl+shift+n"))?;
        w.app.type_text("Session name", "work")?;
        w.app.press("Create session")?;
        assert!(
            w.drain()
                .iter()
                .any(|c| matches!(c,Command::New(label) if label=="work"))
        );
    }
    Ok(())
}

#[test]
fn invalid_local_defaults_never_replace_the_login_shell() -> Result<(), String> {
    let mut w = Workspace::with(local())?;
    settings(&mut w)?;
    w.app.type_text("Default folder", "projects")?;
    w.app.press("Save local defaults")?;
    w.app
        .wait_for_within("Enter an absolute folder path.", WAIT)?;
    w.app.press("Use server defaults")?;
    w.app.type_text("Startup command", "/bin/sh; /bin/date")?;
    w.app.press("Save local defaults")?;
    w.app
        .wait_for_within("Enter one command and its arguments.", WAIT)?;
    w.app.press("Done")?;
    w.app.press_key(platform("cmd+t", "ctrl+shift+t"))?;
    assert_eq!(
        w.request("session.new_window")["layout"]["block"]["options"],
        json!({})
    );
    Ok(())
}

#[test]
fn choosing_and_resetting_an_ssh_agent_preserves_local_shell_choices() -> Result<(), String> {
    let mut w = Workspace::with(local())?;
    settings(&mut w)?;
    w.app.type_text("Startup command", "/bin/zsh -l")?;
    w.app.press("Save local defaults")?;
    w.app.press("Done")?;
    w.app.press("Settings")?;
    w.app.type_text("Search settings", "SSH agent")?;
    w.app.type_text("SSH agent socket", "socket")?;
    w.app.press("Save SSH agent")?;
    w.app
        .wait_for_within("Enter the full path to the SSH agent socket.", WAIT)?;
    w.app.press("Use system SSH settings")?;
    w.app
        .type_text("SSH agent socket", "/tmp/key agent/socket")?;
    w.app.press("Save SSH agent")?;
    w.app
        .wait_for_within("Saved. Reconnect to use the new agent.", WAIT)?;
    w.app.press("Done")?;
    let mut reopened = Workspace::at(local(), w.dir)?;
    reopened.app.press("Settings")?;
    reopened.app.type_text("Search settings", "SSH agent")?;
    reopened
        .app
        .wait_for_within("/tmp/key agent/socket", WAIT)?;
    reopened.app.press("Use system SSH settings")?;
    reopened.app.press("Done")?;
    reopened.app.press_key(platform("cmd+t", "ctrl+shift+t"))?;
    assert_eq!(
        reopened.request("session.new_window")["layout"]["block"]["options"]["command"],
        json!(["/bin/zsh", "-l"])
    );
    Ok(())
}

use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const LIMIT: Duration = Duration::from_millis(1850);

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mpx"));
    c.current_dir(dir)
        .env_clear()
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|p| ("LLVM_PROFILE_FILE", p)))
        .env("HOME", dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("MPX_STATE_DIR", dir.join("store"))
        .env("XDG_CONFIG_HOME", dir.join("client config"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("TMPDIR", dir)
        .env("SHELL", "/bin/sh")
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .args(args);
    c
}
async fn output(mut cmd: Command) -> String {
    let result = cmd.output().await.unwrap();
    assert!(
        result.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}
async fn term(dir: &Path, args: &[&str]) -> Value {
    let mut cmd = command(dir, &["terminfo"]);
    cmd.arg("--json").args(args);
    serde_json::from_str(&output(cmd).await).unwrap()
}

#[tokio::test]
async fn preview_and_overrides_do_not_install_entries_or_contact_the_server() {
    timeout(LIMIT, async {
        let tmp = tempfile::Builder::new()
            .prefix("tt")
            .tempdir_in("/tmp")
            .unwrap();
        let root = tmp.path();
        let source = output(command(root, &["rex", "terminfo", "show"])).await;
        assert!(source.contains("xterm-rex|") && source.contains("use=xterm-256color"));
        // Another terminal's account settings never affect mpx's plan.
        let other = root.join("client config/rex");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("terminfo-hosts"), "*.invalid").unwrap();
        fs::write(other.join("ssh_config"), "unrelated").unwrap();
        let plan = term(root, &["setup", "--dry-run"]).await;
        assert_eq!(
            plan["guard"]["path"],
            root.join("client config/mpx/ssh_config").to_str().unwrap()
        );
        assert_eq!(plan["entry"]["status"], "would install");
        assert_eq!(plan["include"]["status"], "added");
        assert!(!root.join(".ssh").exists() && !root.join(".terminfo").exists());
        let mut c = command(root, &["terminfo", "status", "--json"]);
        c.env("REX_TERM", "xterm-kitty");
        let status: Value = serde_json::from_str(&output(c).await).unwrap();
        assert_eq!(status["term"], "xterm-kitty");
        assert_eq!(status["auto_term"], "xterm-256color");
        assert_eq!(status["hosts"], Value::Null);
        assert_eq!(
            command(root, &["terminfo", "status"])
                .env("REX_TERM", "bad\nname")
                .output()
                .await
                .unwrap()
                .status
                .code(),
            Some(2)
        );
        assert_eq!(
            term(root, &["remove", "--dry-run"]).await["guard"]["status"],
            "absent"
        );
        assert!(!root.join("mpx").exists());
    })
    .await
    .unwrap()
}

async fn downgraded(root: &Path, host: &str, term: &str) -> bool {
    let output = Command::new("/usr/bin/ssh")
        .env_clear()
        .env("HOME", root)
        .env("SHELL", "/bin/sh")
        .env("TERM", term)
        .args(["-G", "-T", "-F"])
        .arg(root.join(".ssh/config"))
        .arg(host)
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).contains("setenv TERM=xterm-256color")
}

#[tokio::test]
async fn existing_ssh_settings_survive_install_repetition_and_removal() {
    if !Path::new("/usr/bin/tic").is_file() || !Path::new("/usr/bin/ssh").is_file() {
        return;
    }
    timeout(LIMIT, async {
        let tmp = tempfile::Builder::new()
            .prefix("tt")
            .tempdir_in("/tmp")
            .unwrap();
        let root = tmp.path();
        let ssh = root.join(".ssh/config");
        fs::create_dir(root.join(".ssh")).unwrap();
        let user = "# keep formatting\nHost userhost\n    User owner";
        fs::write(&ssh, user).unwrap();
        let entry = term(root, &["setup", "--entry-only"]).await;
        assert_eq!(entry["entry"]["status"], "installed");
        assert_eq!(fs::read_to_string(&ssh).unwrap(), user);
        assert_eq!(term(root, &["status"]).await["term"], "xterm-256color");
        let first = term(root, &["setup"]).await;
        assert_eq!(first["entry"]["status"], "unchanged");
        assert_eq!(first["guard"]["status"], "written");
        assert_eq!(term(root, &["setup"]).await["include"]["status"], "present");
        assert_eq!(
            fs::read_to_string(&ssh)
                .unwrap()
                .matches("Include ")
                .count(),
            1
        );
        let status = term(root, &["status"]).await;
        assert_eq!(status["term"], "xterm-rex");
        assert!(downgraded(root, "example.invalid", "xterm-rex").await);
        assert!(!downgraded(root, "example.invalid", "linux").await);
        assert_eq!(
            term(root, &["remove"]).await["include"]["status"],
            "removed"
        );
        assert_eq!(fs::read_to_string(&ssh).unwrap(), user);
        assert!(Path::new(status["entry"].as_str().unwrap()).is_file());
        assert_eq!(term(root, &["status"]).await["term"], "xterm-256color");
    })
    .await
    .unwrap()
}

fn ssh_fixture(root: &Path) {
    let ssh = root.join("ssh");
    // Replace only the explicitly requested remote login. Any
    // unexpected destination or missing login constraint fails.
    super::fixture::link_tool("terminfo-ssh", &ssh);
}

#[tokio::test]
async fn a_failed_install_leaves_both_hostnames_unregistered() {
    timeout(LIMIT, async {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        ssh_fixture(root);
        let failed = command(root, &["terminfo", "host", "install", "other"])
            .output()
            .await
            .unwrap();
        assert!(!failed.status.success());
        assert_eq!(term(root, &["host", "ls"]).await["hosts"], Value::Null);
        assert!(!root.join(".ssh/config").exists());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_host_needs_a_successful_install_before_its_name_is_exempted() {
    if !Path::new("/usr/bin/tic").is_file() || !Path::new("/usr/bin/ssh").is_file() {
        return;
    }
    timeout(LIMIT, async {
        let tmp = tempfile::Builder::new()
            .prefix("tt")
            .tempdir_in("/tmp")
            .unwrap();
        let root = tmp.path();
        term(root, &["setup"]).await;
        ssh_fixture(root);
        let installed = term(
            root,
            &["host", "install", "dev@Alias.invalid", "--", "-p", "2200"],
        )
        .await;
        assert_eq!(
            installed["hosts"],
            json!(["alias.invalid", "machine.invalid"])
        );
        assert!(
            fs::read_to_string(root.join("source"))
                .unwrap()
                .starts_with("# mpx")
        );
        assert!(!downgraded(root, "alias.invalid", "xterm-rex").await);
        assert!(downgraded(root, "other.invalid", "xterm-rex").await);
        term(root, &["host", "forget", "ALIAS.invalid"]).await;
        assert!(downgraded(root, "alias.invalid", "xterm-rex").await);
        assert_eq!(
            output(command(root, &["terminfo", "host", "list"])).await,
            "machine.invalid\n"
        );
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_symlink_or_an_unrelated_guard_is_never_replaced() {
    timeout(LIMIT, async {
        let tmp = tempfile::Builder::new()
            .prefix("tt")
            .tempdir_in("/tmp")
            .unwrap();
        let root = tmp.path();
        let config = root.join(".ssh/config");
        fs::create_dir(root.join(".ssh")).unwrap();
        let guard = root.join("client config/mpx/ssh_config");
        fs::create_dir_all(guard.parent().unwrap()).unwrap();
        fs::write(&guard, "a separate tool owns this").unwrap();
        let cmd = || command(root, &["terminfo", "remove"]);
        assert!(!cmd().output().await.unwrap().status.success());
        symlink(&guard, &config).unwrap();
        assert!(!cmd().output().await.unwrap().status.success());
        assert!(config.is_symlink());
        assert_eq!(
            fs::read_to_string(&guard).unwrap(),
            "a separate tool owns this"
        );
        fs::write(guard.parent().unwrap().join("terminfo-hosts"), "*.invalid").unwrap();
        assert!(
            !command(root, &["terminfo", "host", "ls"])
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn rex_term_selects_real_pty_type_even_with_no_guard_or_ssh_client() {
    timeout(LIMIT, async {
        let tmp = tempfile::Builder::new()
            .prefix("tt")
            .tempdir_in("/tmp")
            .unwrap();
        let root = tmp.path();
        let socket = root.join("run/control");
        let ep = format!("unix://{}", socket.display());
        let mut server = command(root, &["server", "run", "--listen", &ep, "--restore=false"])
            .env("REX_TERM", "mpx-test-256")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        while !socket.exists() {
            assert!(server.try_wait().unwrap().is_none());
            tokio::task::yield_now().await;
        }
        let text = output(command(
            root,
            &[
                "-S",
                &ep,
                "--autostart=false",
                "new",
                "term",
                "--json",
                "--shell=none",
                "--",
                "/bin/sh",
                "-c",
                "printf %s \"$TERM\" > \"$HOME/observed\"; exec /bin/cat",
            ],
        ))
        .await;
        assert!(serde_json::from_str::<Value>(&text).unwrap()["session_id"].is_string());
        while fs::metadata(root.join("observed")).map_or(true, |m| m.len() == 0) {
            tokio::task::yield_now().await;
        }
        output(command(root, &["-S", &ep, "server", "stop"])).await;
        assert!(server.wait().await.unwrap().success());
        assert_eq!(
            fs::read_to_string(root.join("observed")).unwrap(),
            "mpx-test-256"
        );
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn system_setup_is_explicit_never_touches_the_account_and_preserves_a_live_entry() {
    use mpx::rex::cli::{SystemTerminfo::*, system_guard_active};
    if !Path::new("/usr/bin/tic").is_file() || !Path::new("/usr/bin/ssh").is_file() {
        return;
    }
    timeout(LIMIT, async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let home = root.join("home/user");
        let entry = root.join("usr/share/terminfo");
        let config = root.join("etc/ssh/ssh_config");
        let guard = root.join("etc/ssh/ssh_config.d/50-mpx.conf");
        let plan = Install.apply(root, true).await.unwrap();
        assert_eq!(plan["entry"]["status"], "would install");
        assert_eq!(plan["system_guard"]["path"], guard.to_str().unwrap());
        assert!(!entry.exists() && !guard.exists());
        let done = Install.apply(root, false).await.unwrap();
        assert_eq!(done["entry"]["status"], "installed");
        let compiled = [entry.join("78/xterm-rex"), entry.join("x/xterm-rex")]
            .into_iter()
            .find(|p| p.is_file())
            .unwrap();
        for path in [&compiled, &guard] {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o644
            );
        }
        assert!(!system_guard_active(root, &home));
        fs::write(
            &config,
            "Host localhost\n Include /etc/ssh/ssh_config.d/*.conf\n",
        )
        .unwrap();
        assert!(!system_guard_active(root, &home));
        let admin = "# global defaults\n  Include \"/etc/ssh/ssh_config.d/*.conf\"\nHost *\n";
        fs::write(&config, admin).unwrap();
        assert!(system_guard_active(root, &home));
        assert!(!home.exists());
        fs::create_dir_all(home.join(".config/rex")).unwrap();
        fs::write(home.join(".config/rex/ssh_config"), "Match all\n").unwrap();
        assert!(system_guard_active(root, &home));
        fs::create_dir_all(home.join(".config/mpx")).unwrap();
        fs::write(home.join(".config/mpx/ssh_config"), "Match all\n").unwrap();
        assert!(!system_guard_active(root, &home));
        let repeated = Install.apply(root, false).await.unwrap();
        assert_eq!(repeated["system_guard"]["status"], "unchanged");
        assert_eq!(repeated["entry"]["status"], "unchanged");
        assert_eq!(
            Remove.apply(root, true).await.unwrap()["system_guard"]["status"],
            "removed"
        );
        assert!(guard.is_file());
        Remove.apply(root, false).await.unwrap();
        assert!(!guard.exists() && compiled.exists());
        assert_eq!(fs::read_to_string(&config).unwrap(), admin);
        assert_eq!(
            Remove.apply(root, false).await.unwrap()["system_guard"]["status"],
            "absent"
        );
        fs::write(&guard, "# external").unwrap();
        assert!(Remove.apply(root, false).await.is_err());
        assert!(Install.apply(root, false).await.is_err());
        assert_eq!(fs::read_to_string(&guard).unwrap(), "# external");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn incompatible_install_targets_are_rejected_before_any_changes() {
    timeout(LIMIT, async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for args in [
            &["terminfo", "setup", "--entry-only", "--system", "--dry-run"][..],
            &["terminfo", "status", "--system"],
            &["server", "uninstall", "--system", "--dry-run"],
        ] {
            let p = command(root, args).output().await.unwrap();
            assert_eq!(p.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&p.stderr).contains("--system"));
        }
        if cfg!(target_os = "macos") {
            let p = command(root, &["terminfo", "setup", "--system", "--dry-run"])
                .output()
                .await
                .unwrap();
            assert_eq!(p.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&p.stderr).contains("macOS"));
        }
        assert!(!root.join(".ssh").exists() && !root.join(".terminfo").exists());
    })
    .await
    .unwrap();
}

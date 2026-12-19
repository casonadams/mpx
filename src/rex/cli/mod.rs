//! The same executable can be installed as rex, invoked as mpx rex, or
//! used via mpx's top-level server and API commands.
mod actions;
mod api;
mod args;
mod commands;
mod copy;
mod create;
mod guide;
mod hosts;
mod lookup;
mod movement;
mod open;
mod output;
mod resources;
mod scripts;
mod server;
#[cfg(unix)]
mod service;
mod skill;
pub use skill::{AgentPlan, AgentScope, AgentStatus};
mod terminfo;
#[cfg(unix)]
mod tunnel;
pub(crate) use lookup::session_target;
pub use server::{default_endpoint, endpoints, open};
pub(crate) use server::{open_native, open_with};
mod wait;
use super::{
    Error, Result,
    remote::{Control, Endpoint},
};
pub use actions::arguments as action_arguments;
pub use args::Args;
use commands::execute;
pub use create::{options, split};
pub use guide::usage;
pub use movement::resize_request;
pub use output::{inspection, listing};
use serde_json::{Value, json};
use std::path::Path;
pub use terminfo::{SystemTerminfo, system_guard_active};
use tokio::time::timeout;

pub(crate) fn browser(argv: &[String]) -> bool {
    argv.first()
        .and_then(|s| Path::new(s).file_stem())
        .and_then(|name| name.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("rex-open"))
}

pub fn arguments(argv: &[String]) -> Option<&[String]> {
    let exe = Path::new(argv.first()?).file_stem()?.to_str()?;
    let args = argv.get(1..)?;
    if exe.eq_ignore_ascii_case("rex") {
        return Some(args);
    }
    match args.first()?.as_str() {
        "rex" => args.get(1..),
        "server" | "api" | "__internal" | "hosts" | "session" | "window" | "block" | "client"
        | "actions" | "keymap" | "do" | "config" | "cp" | "whoami" | "send-key" | "events"
        | "tui" | "gui" | "skill" | "terminfo" | "open" | "-S" | "--server" => Some(args),
        v if v.starts_with("--server=") || v.starts_with("-S") => Some(args),
        _ => None,
    }
}

pub(crate) type GuiLauncher<'a> = &'a mut dyn FnMut(Args) -> Result<i32>;

pub(crate) async fn main(args: &[String], rex: bool, gui: GuiLauncher<'_>) -> i32 {
    match run(args, rex, gui).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e}");
            match e.code {
                "method_not_found" | "not_found" | "session_not_found" => 3,
                "bad_request" => 2,
                "server_unavailable" => 4,
                _ => 1,
            }
        }
    }
}

async fn run(args: &[String], rex: bool, gui: GuiLauncher<'_>) -> Result<i32> {
    let mut a = Args::parse(args)?;
    a.rex = rex;
    if a.get("autostart").is_none() && std::env::var("REX_AUTOSTART").as_deref() == Ok("0") {
        a.flags.insert("autostart".into(), vec!["false".into()]);
    }
    if let Some(help) = usage(&a)? {
        if !help.is_empty() {
            println!("{help}");
        }
        return Ok(0);
    }
    if a.word(0) == "version" || a.flag("version") {
        if a.flag("json") {
            pretty(&super::rpc::version())?
        } else {
            println!(
                "mpx {} (Rex API revision {})",
                env!("CARGO_PKG_VERSION"),
                super::REVISION
            )
        }
        return Ok(0);
    }
    if a.word(0) == "config" && a.word(1) == "check" {
        return actions::check(&a);
    }
    if a.word(0) == "terminfo" {
        return terminfo::run(&a).await;
    }
    if a.word(0) == "skill"
        || (a.word(0) == "__internal" && matches!(a.word(1), "skill" | "session-start"))
    {
        return skill::run(&a);
    }
    if a.word(0) == "open" {
        return open::run(&a).await;
    }
    if matches!(a.word(0), "tui" | "gui") {
        if a.rex
            && let server::Route::Account(endpoints) = server::route(&a).await?
        {
            a.account = endpoints;
        }
        if a.word(0) == "tui" {
            return super::tui::run(&a).await;
        }
        return gui(a);
    }
    if a.word(0) == "cp" {
        return copy::run(a).await;
    }
    if a.word(0) == "hosts" {
        return hosts::run(&a).await;
    }
    if (a.word(0), a.word(1)) == ("__internal", "ssh-tunnel") {
        #[cfg(unix)]
        return Ok(tunnel::run(&a).await);
        #[cfg(not(unix))]
        return Err(Error::bad("ssh-tunnel requires Unix sockets"));
    }
    if a.word(0) == "server" && matches!(a.word(1), "install" | "uninstall") {
        #[cfg(unix)]
        return service::run(&a).await;
        #[cfg(not(unix))]
        return Err(Error::bad(
            "service installation requires a systemd user manager",
        ));
    }
    let terminal = commands::Terminal::prepare(&a)?;
    let endpoints = server::selected(&a).await?;
    let endpoint = &endpoints[0];
    if matches!((a.word(0), a.word(1)), ("server", "stop" | "logs"))
        && endpoints.iter().any(super::remote::Endpoint::is_ssh)
    {
        return Err(Error::bad(format!(
            "server {} requires a local server",
            a.word(1)
        )));
    }
    if (a.word(0), a.word(1)) == ("server", "stop") && a.flag("discard") {
        return server::stop_and_discard(&a, &endpoints).await;
    }
    if (a.word(0), a.word(1)) == ("server", "logs") {
        let state = server::directories(&a, endpoint)?.state_dir;
        let path = super::logs::path(&state, &endpoint.uri());
        return super::logs::show(&a, &path).await;
    }
    if a.word(0) == "server" && a.word(1) == "run" {
        server::run(&a, endpoint).await?;
        return Ok(0);
    }
    if a.word(0) == "__internal" && a.word(1) == "dial-stdio" {
        let transport = timeout(a.timeout()?, server::connect(&a, endpoint))
            .await
            .map_err(|_| Error::internal("connection timeout"))??;
        server::dial(transport).await?;
        return Ok(0);
    }
    let (mut control, connected) = server::open(&a, &endpoints, "cli", true).await?;
    let result = match (a.word(0), a.word(1)) {
        ("server", "status" | "start") | ("__internal", "autostart-status") => {
            status(&a, &mut control, &connected).await
        }
        ("server", "stop") => control
            .call("server.stop", json!({"if_idle":a.flag("if-idle")}))
            .await
            .map(|_| 0),
        _ => match terminal {
            Some(cmd) => cmd.execute(&a, &mut control).await,
            None => execute(&a, &mut control, &connected).await,
        },
    };
    control.close().await;
    result
}

fn pretty(value: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

async fn server_details(c: &mut Control, connected: &Endpoint) -> Result<(Value, Value)> {
    let mut s = c.call("server.status", json!({})).await?;
    let version = c.call("server.version", json!({})).await?;
    let user = c.call("server.whoami", json!({})).await?;
    s["endpoint"] = json!(connected.uri());
    s["rex_version"] = version["rex_version"].clone();
    s["you"] = user["principal"].clone();
    if s["log_path"].is_null() {
        s["log_path"] = json!("");
    }
    if let Some(o) = s.as_object_mut() {
        o.remove("config");
        o.remove("pairing");
    }
    Ok((s, user))
}

async fn status(a: &Args, c: &mut Control, connected: &Endpoint) -> Result<i32> {
    let (mut s, _) = server_details(c, connected).await?;
    if a.word(0) == "__internal" {
        pretty(&s)?;
        return Ok(0);
    }
    #[cfg(unix)]
    let addresses = if connected.is_local_listener(&s) {
        let login = super::remote::local_ssh_target();
        let tailnet = super::remote::tailscale_ips().await;
        connected.connection_addresses(&login, &tailnet)
    } else {
        Vec::new()
    };
    if a.flag("json") {
        #[cfg(unix)]
        {
            s["connection_addresses"] = json!(
                addresses
                    .iter()
                    .map(|address| { json!({"label":address.label, "uri":address.uri}) })
                    .collect::<Vec<_>>()
            );
        }
        #[cfg(not(unix))]
        {
            s["connection_addresses"] = json!([]);
        }
        pretty(&s)?;
    } else {
        print!("{}", output::status(&s, None));
        #[cfg(unix)]
        if !addresses.is_empty() {
            println!("\nRex connection addresses:");
            for address in addresses {
                println!("  {}: {}", address.label, address.uri);
            }
        }
    }
    Ok(0)
}

/// Find a native desktop install beside the CLI, in a bundle or on PATH.
pub fn desktop(a: &Args, exe: &Path) -> Result<i32> {
    use std::process::Command;
    let name = if cfg!(windows) {
        "mpx-gui.exe"
    } else {
        "mpx-gui"
    };
    let mut candidates = vec![exe.with_file_name(name)];
    if cfg!(debug_assertions) {
        candidates.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("desktop/target/debug")
                .join(name),
        );
    }
    if cfg!(target_os = "macos") {
        candidates.push("/Applications/mpx.app/Contents/MacOS/mpx".into());
    }
    let mut launcher = Command::new(
        candidates
            .iter()
            .find(|p| p.is_file())
            .map_or(Path::new(name), |p| p.as_path()),
    );
    launcher.arg("gui");
    if let Some(host) = a.get("server") {
        launcher.args(["-S", host]);
    } else if a.rex
        && let Some(host) = a.server_override()
    {
        // The GUI has a different executable name and cannot infer the
        // Rex CLI's default server from its own argv[0].
        launcher.env("MPX_REX_SERVER", host);
    }
    for endpoint in &a.account {
        launcher.arg(format!("--mpx-account-endpoint={}", endpoint.uri()));
    }
    if let Some(session) = a
        .get("session")
        .or_else(|| a.words.get(1).map(String::as_str))
    {
        launcher.args(["-s", session]);
    }
    if let Some(v) = a.get("autostart") {
        launcher.arg(format!("--autostart={v}"));
    }
    let mut app=launcher.spawn().map_err(|e|Error::internal(format!("cannot launch {name} ({e}). Build the Native Shell desktop app and put {name} beside mpx or on PATH.")))?;
    Ok(app.wait()?.code().unwrap_or(1))
}

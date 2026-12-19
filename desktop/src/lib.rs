use mpx::rex::{Error, cli::Args, hosts::Profiles, workspace::Launch};
use nsh_core::prelude::*;
use std::{path::PathBuf, sync::Arc};
pub mod balance;
mod commands;
mod controls;
mod dialogs;
pub mod emulator;
mod font;
mod menubar;
mod navigation;
mod palette;
mod panes;
mod phone;
mod pointer;
mod preferences;
mod question;
pub mod review;
mod root;
pub use root::root_with;
mod shell;
mod startup;
mod state;
pub mod theme;
pub mod tray;

#[native_module("mpx/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    // The native packager can supply its own main. Route a server
    // subprocess before mounting a window in that build as well.
    let embedded = use_context::<Arc<Args>>();
    let first = std::env::args().nth(1);
    if embedded.is_none() && matches!(first.as_deref(), Some("rex" | "server")) {
        std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
    }
    let explicit_workspace = embedded.is_some() || first.as_deref() == Some("gui");
    let args = embedded.map_or_else(|| Args::desktop(std::env::args().skip(1)).map(Arc::new), Ok);
    let launch = args
        .as_ref()
        .ok()
        .and_then(|a| Launch::from_args(a, &mut Profiles::default()).ok());
    let target = args
        .as_ref()
        .is_ok_and(|a| a.get("server").is_some() || a.get("session").is_some());
    let settings = tray::Options {
        server_only: !explicit_workspace && !target,
        path: mpx::store::state_dir().join("desktop/tray.json"),
        foreground: args.as_ref().is_ok_and(|a| a.get("server").is_some())
            || launch
                .as_ref()
                .is_none_or(|l| l.host != "Local" || l.session.is_some()),
        autostart: launch.as_ref().is_some_and(|l| l.autostart),
        local: launch
            .map(|l| l.local)
            .unwrap_or_else(|| mpx::rex::cli::default_endpoint(&mpx::ipc::socket_dir())),
        #[cfg(unix)]
        ssh_target: mpx::rex::remote::local_ssh_target,
    };
    #[cfg(target_os = "macos")]
    if !settings.server_only {
        enable_key_repeat();
    }
    tray::application(settings, move || {
        let options = AppOptions {
            profile_path: Profiles::path(),
            theme_dir: mpx::config::Config::directory().map(|dir| dir.join("themes")),
            font_path: mpx::store::state_dir().join("desktop/font.json"),
            font_families: font::installed,
            agents: mpx::rex::cli::AgentScope::local().ok(),
            #[cfg(unix)]
            ssh_target: mpx::rex::remote::local_ssh_target,
            #[cfg(unix)]
            tailnet_lookup: || Box::pin(mpx::rex::remote::tailscale_ips()),
        };
        workspace(options, |profiles| {
            Launch::from_args(args.as_ref().map_err(Clone::clone)?, profiles)
        })
        .into_element()
    })
}

#[cfg(target_os = "macos")]
fn enable_key_repeat() {
    use objc2_foundation::{NSDictionary, NSNumber, NSUserDefaults, ns_string};
    let key = ns_string!("ApplePressAndHoldEnabled");
    let value = NSNumber::numberWithBool(false);
    let defaults = NSDictionary::from_slices(&[key], &[value.as_ref()]);
    // SAFETY: the dictionary is a process-local property-list fallback, not a preference write.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

#[cfg(unix)]
pub type TailnetLookup =
    fn() -> std::pin::Pin<Box<dyn Future<Output = Vec<std::net::IpAddr>> + Send>>;

/// Device-local preferences and system services, independent of which
/// workspace is currently connected.
pub struct AppOptions {
    pub profile_path: PathBuf,
    /// Local color files offered by the theme picker, independent of the server.
    pub theme_dir: Option<PathBuf>,
    pub font_path: PathBuf,
    pub font_families: fn() -> Vec<String>,
    pub agents: Option<mpx::rex::cli::AgentScope>,
    #[cfg(unix)]
    pub ssh_target: fn() -> String,
    #[cfg(unix)]
    pub tailnet_lookup: TailnetLookup,
}

/// Mount the workspace inside a native window. Resolve the initial route
/// before opening a connection.
pub fn workspace(
    options: AppOptions,
    launch: impl FnOnce(&mut Profiles) -> Result<Launch, Error>,
) -> impl IntoElement {
    let quick = std::cell::Cell::new(tray::is_quick());
    workspace_with(options, launch, move |connect, retry| {
        if quick.replace(false) {
            connect.start_quick()
        } else {
            connect.start_desktop(retry)
        }
    })
}

/// A workspace backed by a caller-supplied connection. Each host switch
/// gets its own bounded command channel and independent stream of updates.
pub fn workspace_with(
    options: AppOptions,
    launch: impl FnOnce(&mut Profiles) -> Result<Launch, Error>,
    connect: impl Fn(
        mpx::rex::workspace::Connect,
        Option<mpx::rex::remote::Reconnect>,
    ) -> (
        mpx::rex::workspace::Sender,
        tokio::sync::mpsc::Receiver<mpx::rex::workspace::Update>,
    ) + 'static,
) -> impl IntoElement {
    let ui = state::Ui::new(options, Box::new(connect));
    if let Some(app) = ui.app {
        app.watch_activity(ui);
        app.watch_settings(ui);
    }
    theme::watch_window(ui);
    menubar::install(ui);
    ui.start(launch);
    view()
        .flex_1()
        .child(shell::shell(ui))
        .child(dialogs::dialogs(ui))
}

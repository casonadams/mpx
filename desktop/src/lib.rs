use nsh_core::prelude::*;

pub mod tray;

#[native_module("mpx/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    // Native packagers may supply their own main function.
    if matches!(std::env::args().nth(1).as_deref(), Some("rex" | "server")) {
        std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
    }
    let local = std::env::var("MPX_REX_SERVER")
        .ok()
        .and_then(|value| mpx::rex::remote::Endpoint::direct(&value).ok().flatten())
        .filter(|endpoint| matches!(endpoint, mpx::rex::remote::Endpoint::Local(_)))
        .unwrap_or_else(|| mpx::rex::cli::default_endpoint(&mpx::ipc::socket_dir()));
    tray::application(tray::Options {
        local,
        autostart: std::env::var("REX_AUTOSTART").as_deref() != Ok("0"),
        #[cfg(unix)]
        ssh_target: mpx::rex::remote::local_ssh_target,
    })
}

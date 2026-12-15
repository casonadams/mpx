use mpx::rex::{Error, cli::Args, hosts::Profiles, workspace::Launch};
use nsh_core::element::desktop::window;
use nsh_core::prelude::*;
use std::path::PathBuf;
mod controls;
mod dialogs;
mod emulator;
mod palette;
mod panes;
mod pointer;
mod question;
mod shell;
mod state;

#[native_module("mpx/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    // The native packager can supply its own main. Route a server
    // subprocess before mounting a window in that build as well.
    if std::env::args().nth(1).as_deref() == Some("rex") {
        std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
    }
    window()
        .id("main")
        .title("mpx".to_string())
        .default_size(size(px(1180.), px(752.)))
        .restore_bounds(true)
        .content(|| {
            workspace(Profiles::path(), |profiles| {
                let args = Args::desktop(std::env::args().skip(1))?;
                Launch::from_args(&args, profiles)
            })
        })
}

/// Mount the workspace inside a native window. The host supplies the device
/// profile store and resolves the initial route before opening a connection.
pub fn workspace(
    profile_path: PathBuf,
    launch: impl FnOnce(&mut Profiles) -> Result<Launch, Error>,
) -> impl IntoElement {
    set_color_scheme(Appearance::Dark);
    let ui = state::Ui::new(profile_path);
    ui.start(launch);
    palette::keys(ui);
    view()
        .flex_1()
        .child(shell::shell(ui))
        .child(dialogs::dialogs(ui))
}

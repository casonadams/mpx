#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod native;

fn main() -> impl std::process::Termination {
    // The standalone desktop executable can launch a persistent headless
    // server even when the CLI hasn't been installed on the user's PATH.
    if std::env::args().nth(1).as_deref() == Some("rex") {
        std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
    }
    native::run(
        nsh_core::element::Root::of::<mpx_gui::App>(),
        !cfg!(target_os = "macos"),
    )
}

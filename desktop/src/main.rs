#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod native;

fn main() -> impl std::process::Termination {
    // The standalone desktop executable can launch a persistent headless
    // server even when the CLI hasn't been installed on the user's PATH.
    if matches!(std::env::args().nth(1).as_deref(), Some("rex" | "server")) {
        std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
    }
    // Only a packaged Mac app can register its main executable at login.
    // Look up the identity after dispatching headless server commands.
    #[cfg(target_os = "macos")]
    let login_item = objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .as_deref()
        == Some(objc2_foundation::ns_string!("com.casonadams.mpx"));
    #[cfg(not(target_os = "macos"))]
    let login_item = true;
    native::run(nsh_core::element::Root::of::<mpx_gui::App>(), login_item)
}

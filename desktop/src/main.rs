#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

fn main() -> impl std::process::Termination {
    // The standalone desktop executable can launch a persistent headless
    // server even when the CLI hasn't been installed on the user's PATH.
    if std::env::args().nth(1).as_deref() == Some("rex") {
        std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
    }
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<mpx_gui::App>()),
        platform::AppOptions {
            title: "mpx".into(),
            size: (1180, 752),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "com.casonadams.mpx".into(),
            ..Default::default()
        },
    )
}

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

pub fn run(root: nsh_core::element::Root, login_item: bool) -> impl std::process::Termination {
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "mpx".into(),
            size: (1180, 752),
            // macOS registers the packaged .app by bundle identifier.
            login_item,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "com.casonadams.mpx".into(),
            ..Default::default()
        },
    )
}

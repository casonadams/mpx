use mpx::rex::{cli::Args, hosts::Profiles, remote::Endpoint, workspace::Launch};
use nsh_core::{element::desktop, platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::Headless;
use std::{sync::Arc, time::Duration};

// Present the destination that the workspace will attach to. No process
// arguments, saved hosts, account lookup or sockets participate in this test.
#[component]
fn Destination() -> impl IntoElement {
    let args = use_context::<Arc<Args>>().unwrap_or_default();
    let mut launch = Launch::new(&args, Endpoint::Local("memory".into()), None, true).unwrap();
    launch.use_account(&mut Profiles::default(), &args).unwrap();
    let route = format!(
        "{} / {}",
        launch.host,
        launch.session.as_deref().unwrap_or("first")
    );
    desktop::window()
        .id("main")
        .content(move || text(route.clone()))
}

#[test]
fn a_portable_launch_reaches_the_requested_host_and_positional_session() -> Result<(), String> {
    let args = Arc::new(
        Args::parse(&[
            "gui".into(),
            "-S".into(),
            "office".into(),
            "release candidate".into(),
        ])
        .unwrap(),
    );
    let root = mpx_gui::root_with::<Destination>(move || provide_context(args.clone()));
    let mut config = EngineConfig::new(root);
    config.environment.os = Os::MacOs;
    let mut app = Headless::start(config).unwrap();
    app.first_render()?;
    app.wait_for_within("office / release candidate", Duration::from_millis(150))
}

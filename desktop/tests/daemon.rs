//! Exercise the public workspace in the same NSH engine as the app, with
//! temporary profiles and no display or account server.
mod daemon {
    mod profiles;
    #[cfg(unix)]
    mod sessions;
    use mpx::rex::{hosts::Profiles, remote::Endpoint, workspace::Launch};
    use nsh_core::prelude::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;
    use std::{path::Path, time::Duration};

    const WAIT: Duration = Duration::from_millis(160);

    #[derive(Debug, Clone, PartialEq, Props)]
    struct ShellProps {
        store: Prop<String>,
        local: Prop<String>,
    }

    #[component]
    fn Shell(props: ShellProps, _cx: Scope<NoEvent>) -> impl IntoElement {
        let path = props.store.get();
        let local = props.local.get();
        mpx_gui::workspace(path.into(), |_| {
            Ok(Launch {
                host: if local.is_empty() { "Missing" } else { "Local" }.into(),
                local: Endpoint::Local(local),
                autostart: false,
                session: Some("day".into()),
            })
        })
    }

    fn open(path: &Path, local: String) -> Headless {
        let store = path.to_string_lossy().into_owned();
        let root = nsh_testing::windowed_root_with::<Shell>(move || ShellProps {
            store: store.clone().into(),
            local: local.clone().into(),
        });
        let mut config = EngineConfig::new(root);
        config.viewport = size(px(1120.), px(700.));
        use nsh_core::platform::Os;
        config.environment.os = if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        };
        let mut host = Headless::start(config).unwrap();
        host.first_render().unwrap();
        host
    }
}

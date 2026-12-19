//! Exercise the public workspace in the same NSH engine as the app, with
//! temporary profiles and no display or account server.
mod daemon {
    mod agents;
    #[cfg(target_os = "macos")]
    mod banners;
    mod fixture;
    mod gestures;
    mod layout;
    mod navigation;
    mod paths;
    mod preferences;
    mod profiles;
    mod review;
    #[cfg(unix)]
    mod sessions;
    mod shortcuts;
    #[cfg(unix)]
    mod startup;
    mod tabs;
    mod themes;
    mod tray;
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
        workspace(props.store.get(), props.local.get())
    }

    #[cfg(unix)]
    #[component]
    fn Desktop(props: ShellProps, _cx: Scope<NoEvent>) -> impl IntoElement {
        let path = props.store.get();
        let local = props.local.get();
        let connection = use_context::<fixture::Connection>();
        mpx_gui::tray::application(
            mpx_gui::tray::Options {
                path: Path::new(&path).with_file_name("tray.json"),
                local: Endpoint::Local(local.clone()),
                autostart: false,
                foreground: true,
                server_only: false,
                ssh_target: || "dev@studio.local".into(),
            },
            move || {
                if let Some(link) = &connection {
                    provide_context(link.clone());
                }
                workspace(path.clone(), local.clone())
            },
        )
    }

    fn workspace(path: String, local: String) -> impl IntoElement {
        let options = mpx_gui::AppOptions {
            font_path: Path::new(&path).with_file_name("font.json"),
            agents: Some(
                mpx::rex::cli::AgentScope::at(Path::new(&path).parent().unwrap().into()).unwrap(),
            ),
            theme_dir: Some(Path::new(&path).with_file_name("themes")),
            profile_path: path.into(),
            font_families: || {
                vec![
                    "JetBrains Mono".into(),
                    "Menlo".into(),
                    "Fira Code".into(),
                    "Fira Code".into(),
                    ".Hidden".into(),
                    "Line\nBreak".into(),
                ]
            },
            #[cfg(unix)]
            ssh_target: || "dev@studio.local".into(),
            #[cfg(unix)]
            tailnet_lookup: || Box::pin(async { vec!["100.101.102.103".parse().unwrap()] }),
        };
        let launch = move |_: &mut Profiles| {
            Ok(Launch {
                host: if local.is_empty() { "Missing" } else { "Local" }.into(),
                local: Endpoint::Local(local),
                autostart: false,
                session: Some("day".into()),
            })
        };
        if let Some(connection) = use_context::<fixture::Connection>() {
            return mpx_gui::workspace_with(options, launch, move |_, _| connection.open())
                .into_element();
        }
        mpx_gui::workspace(options, launch).into_element()
    }

    fn open(path: &Path, local: String) -> Headless {
        open_with(path, local, None)
    }

    fn open_with(path: &Path, local: String, connection: Option<fixture::Connection>) -> Headless {
        let store = path.to_string_lossy().into_owned();
        let root = nsh_testing::windowed_root_with::<Shell>(move || {
            if let Some(connection) = &connection {
                provide_context(connection.clone());
            }
            ShellProps {
                store: store.clone().into(),
                local: local.clone().into(),
            }
        });
        engine(root)
    }

    #[cfg(unix)]
    fn launch_desktop(path: &Path, local: String) -> Headless {
        let store = path.to_string_lossy().into_owned();
        engine(nsh_core::element::Root::new::<Desktop>(move || {
            ShellProps {
                store: store.clone().into(),
                local: local.clone().into(),
            }
        }))
    }

    fn engine(root: nsh_core::element::Root) -> Headless {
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

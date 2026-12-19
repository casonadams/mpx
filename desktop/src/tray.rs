//! Native tray controls for the local server.
mod server;
pub use server::{Request, Review, Running, manage};

use mpx::rex::remote::Endpoint;
use nsh_core::{
    desktop::{LaunchAtLoginError, QuitMode},
    element::{
        ImageSrc,
        desktop::{self, MenuItem},
    },
    prelude::*,
};
use std::{sync::LazyLock, time::Duration};

pub struct Options {
    pub local: Endpoint,
    pub autostart: bool,
    #[cfg(unix)]
    pub ssh_target: fn() -> String,
}

#[derive(Clone, Copy)]
pub(crate) struct App {
    root: Owner,
    options: Stored<Options>,
    login: Signal<Option<bool>>,
    status: Signal<server::Status>,
    check: Stored<u64>,
    busy: Signal<bool>,
    notice: Signal<String>,
    restart_review: Signal<Option<Review>>,
}

pub fn application(options: Options) -> impl IntoElement {
    let autostart = options.autostart;
    let app = App {
        root: Owner::current(),
        options: stored(options),
        login: signal(None),
        status: signal(None),
        check: stored(0),
        busy: signal(false),
        notice: signal(String::new()),
        restart_review: signal(None),
    };
    desktop::set_quit_mode(QuitMode::Explicit);
    effect(move || app.render());
    spawn(async move {
        app.login.set(Some(desktop::launch_at_login().await));
        app.run(if autostart {
            Request::Start
        } else {
            Request::Inspect
        });
        loop {
            timer(Duration::from_secs(15)).await;
            app.run(Request::Inspect);
        }
    });
    view()
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("mpx-control")
            .enable_all()
            .build()
            .expect("start client workers")
    });
    &RUNTIME
}

impl App {
    fn run(self, request: Request) {
        if self.busy.get_untracked() {
            return;
        }
        // Explicit commands supersede pending passive inspections.
        let inspection = matches!(request, Request::Inspect);
        if !inspection {
            self.restart_review.set(None);
            self.busy.set(true);
        }
        let check = self.check.get().wrapping_add(1);
        self.check.replace(check);
        let local = self.options.with(|o| o.local.clone());
        self.root.run(move || {
            spawn(async move {
                let state = runtime()
                    .spawn(manage(local, request))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                if self.check.get() == check {
                    self.status.set(Some(state));
                    if !inspection {
                        self.busy.set(false);
                    }
                }
            });
        });
    }

    fn refresh(self) {
        self.notice.set(String::new());
        self.run(Request::Inspect);
        if self.login.get_untracked().is_some() {
            self.login.set(None);
            self.root.run(move || {
                spawn(async move {
                    self.login.set(Some(desktop::launch_at_login().await));
                });
            });
        }
    }

    fn toggle_login(self, enable: bool) {
        self.login.set(None);
        self.notice.set(String::new());
        self.root.run(move || {
            spawn(async move {
                let result = desktop::set_launch_at_login(enable).await;
                let enabled = desktop::launch_at_login().await;
                let message = match result {
                    Err(LaunchAtLoginError::Unavailable) => {
                        "Use the packaged mpx app to change login items".into()
                    }
                    Err(error) => error.to_string(),
                    Ok(()) if enable && !enabled => {
                        "Approve mpx in your system’s login settings".into()
                    }
                    Ok(()) => String::new(),
                };
                self.login.set(Some(enabled));
                self.notice.set(message);
            });
        });
    }

    #[cfg(unix)]
    fn copy_address(self) {
        let uri = self
            .options
            .with(|o| o.local.phone_address(&(o.ssh_target)()));
        match uri {
            Ok(uri) => self.copy(uri, "Rex SSH address copied"),
            Err(e) => self.notice.set(e.message),
        }
    }

    fn copy(self, value: String, success: &'static str) {
        self.root.run(move || {
            spawn(async move {
                self.notice.set(match set_clipboard(value).await {
                    ClipboardWrite::Failed => "Clipboard unavailable".into(),
                    _ => success.into(),
                });
            });
        });
    }

    fn render(self) {
        let status = self.status.get();
        let busy = self.busy.get();
        let running = match &status {
            Some(Ok(Some(server))) => Some(server),
            _ => None,
        };
        let title = server::title(&status);
        let mut items = vec![MenuItem::new(&title).disabled(true)];
        if let Some(Err(error)) = status.as_ref() {
            items.push(MenuItem::new(short(error)).disabled(true));
        }
        let notice = self.notice.get();
        if !notice.is_empty() {
            items.push(MenuItem::new(short(&notice)).disabled(true));
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Copy Local Socket").on_select(move || {
            self.copy(self.options.with(|o| o.local.uri()), "Local socket copied");
        }));
        if let Some(server) = running {
            #[cfg(unix)]
            items
                .push(MenuItem::new("Copy Rex SSH Address").on_select(move || self.copy_address()));
            if let Some(restart) = self.restart_item(server, busy) {
                items.push(restart);
            }
            let expected = server.clone();
            let confirm = expected.stop_label();
            items.push(
                MenuItem::submenu(
                    "Stop Local Server",
                    [
                        MenuItem::new("Disconnects all devices").disabled(true),
                        MenuItem::new(confirm)
                            .destructive(true)
                            .on_select(move || self.run(Request::Stop(expected.clone()))),
                    ],
                )
                .disabled(busy),
            );
        } else if matches!(status, Some(Ok(None))) {
            items.push(
                MenuItem::new("Start Local Server")
                    .disabled(busy)
                    .on_select(move || self.run(Request::Start)),
            );
        }
        items.push(
            MenuItem::new("Refresh Status")
                .disabled(busy)
                .on_select(move || self.refresh()),
        );
        items.push(MenuItem::separator());
        let login = self.login.get();
        items.push(
            MenuItem::new("Start at Login")
                .disabled(login.is_none())
                .checked(login.unwrap_or_default())
                .on_select(move || self.toggle_login(login != Some(true))),
        );
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Quit Tray").on_select(desktop::quit));
        desktop::set_tray(
            desktop::tray()
                .icon(icon(running.is_some()))
                .tooltip(title)
                .menu(items),
        );
    }
}

fn short(message: &str) -> String {
    message
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(90)
        .collect()
}

fn sessions(count: u64) -> String {
    format!("{count} session{}", if count == 1 { "" } else { "s" })
}

fn icon(running: bool) -> ImageSrc {
    let fill = if running { "#77dfc0" } else { "none" };
    ImageSrc::svg_markup(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#77dfc0" stroke-width="2" stroke-linejoin="round" stroke-linecap="round">
        <path d="M13 20H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v6M14 4v9M6 9l3 3-3 3"/>
        <circle cx="19" cy="18" r="3" fill="{fill}"/></svg>"##
    ))
}

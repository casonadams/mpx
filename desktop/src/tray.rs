//! Native app controls live at the application root. Closing the workspace
//! drops its subscriptions. Opening it again mounts a fresh client.
mod attention;
mod quick;
mod server;
mod windows;
pub(crate) use quick::{QUICK, is_quick};
pub use quick::{QuickEdge, QuickWindow};
pub use server::{Request, Review, Running, manage};
pub(crate) use windows::TearOff;

use crate::{preferences, state::runtime};
use mpx::rex::remote::Endpoint;
use nsh_core::{
    desktop::{LaunchAtLoginError, QuitMode},
    element::{
        ImageSrc,
        desktop::{self, MenuItem, WindowRef},
    },
    prelude::*,
};
use std::{path::PathBuf, time::Duration};

pub struct Options {
    pub local: Endpoint,
    pub path: PathBuf,
    pub foreground: bool,
    pub server_only: bool,
    pub autostart: bool,
    #[cfg(unix)]
    pub ssh_target: fn() -> String,
}

const SHORTCUT: &str = if cfg!(target_os = "macos") {
    "ctrl+cmd+m"
} else {
    "ctrl+alt+m"
};

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Preferences {
    start_hidden: bool,
    global_shortcut: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    quick_shortcut: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    quick_host: String,
    keep_quick_open: bool,
    quick_window: QuickWindow,
}

#[derive(Clone, Copy)]
pub(crate) struct App {
    root: Owner,
    options: Stored<Options>,
    windows: windows::Windows,
    preferences: Signal<Preferences>,
    shortcut: Signal<Option<bool>>,
    quick_key: Signal<Option<String>>,
    login: Signal<Option<bool>>,
    status: Signal<server::Status>,
    open_settings: Signal<Option<(String, crate::theme::Page)>>,
    check: Stored<u64>,
    busy: Signal<bool>,
    notice: Signal<String>,
    restart_review: Signal<Option<Review>>,
    alerts: attention::Alerts,
}

pub fn application<E: IntoElement>(
    options: Options,
    content: impl Fn() -> E + 'static,
) -> impl IntoElement {
    let preferences = preferences::read::<Preferences>(&options.path).unwrap_or_default();
    let server_only = options.server_only;
    let open = !server_only && (options.foreground || !preferences.start_hidden);
    let start = !open && options.autostart;
    let app = App {
        root: Owner::current(),
        options: stored(options),
        windows: windows::Windows::new(open, content),
        preferences: signal(preferences.clone()),
        quick_key: signal(Some(String::new())),
        shortcut: signal(Some(false)),
        login: signal(None),
        status: signal(None),
        open_settings: signal(None),
        check: stored(0),
        busy: signal(false),
        notice: signal(String::new()),
        restart_review: signal(None),
        alerts: attention::Alerts::new(),
    };
    desktop::set_quit_mode(QuitMode::Explicit);
    if !server_only {
        app.enable_workspace(&preferences);
    }
    effect(move || app.render());
    spawn(async move {
        app.login.set(Some(desktop::launch_at_login().await));
        if start {
            app.run(Request::Start);
        } else {
            if open {
                timer(Duration::from_millis(450)).await;
            }
            app.run(Request::Inspect);
        }
        loop {
            timer(Duration::from_secs(15)).await;
            app.run(Request::Inspect);
        }
    });
    app.main_window()
}

impl App {
    fn enable_workspace(self, preferences: &Preferences) {
        desktop::on_reopen(move || self.show());
        self.listen_for_banners();
        if preferences.global_shortcut {
            self.enable_shortcut();
        }
        if !preferences.quick_shortcut.is_empty() {
            let bindings = self.options.with(|o| {
                crate::commands::Overrides::load(&o.path.with_file_name("shortcuts.json"))
            });
            match bindings.global_key(&preferences.quick_shortcut) {
                Ok(key) => self.register_quick(key),
                Err(_) => self
                    .notice
                    .set("Choose another Quick Terminal shortcut.".into()),
            }
        }
    }

    fn show(self) {
        if let Some(window) = self.windows.last() {
            window.focus();
        } else {
            self.windows.main.set(true);
            self.root.run(move || {
                spawn(async move {
                    timer(Duration::from_millis(450)).await;
                    self.run(Request::Inspect);
                });
            });
        }
    }

    fn run(self, request: Request) {
        if self.busy.get_untracked() {
            return;
        }
        // A passive poll must not swap out the native menu under the
        // pointer. An explicit command supersedes any pending inspection.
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
                let task = runtime().spawn(manage(local, request));
                let state = task.await.unwrap_or_else(|e| Err(e.to_string()));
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

    fn save(self, edit: impl FnOnce(&mut Preferences)) -> bool {
        let mut settings = self.preferences.get_untracked();
        edit(&mut settings);
        match self.options.with(|o| preferences::save(&o.path, &settings)) {
            Ok(()) => {
                self.preferences.set(settings);
                self.notice.set(String::new());
                true
            }
            Err(e) => {
                self.notice
                    .set(format!("Could not save tray settings ({e})"));
                false
            }
        }
    }

    fn toggle_window(self) {
        if let Some(window) = self.windows.last()
            && window.state().is_some_and(|s| s.visible && s.focused)
        {
            // Preserve selection, scrollback and in-progress dialogs.
            window.hide();
        } else {
            self.show();
        }
    }

    fn enable_shortcut(self) {
        self.shortcut.set(None);
        self.root.run(move || {
            // Bind to the app owner so closing a window or refreshing the
            // tray can't unregister the key.
            let registered =
                desktop::register_global_shortcut(SHORTCUT, move || self.toggle_window());
            spawn(async move {
                let enabled = registered.await;
                if enabled
                    && !self.preferences.get_untracked().global_shortcut
                    && !self.save(|settings| settings.global_shortcut = true)
                {
                    desktop::unregister_global_shortcut(SHORTCUT);
                    self.shortcut.set(Some(false));
                    return;
                }
                self.shortcut.set(Some(enabled));
                if !enabled {
                    self.notice
                        .set("Global shortcut unavailable or already in use".into());
                }
            });
        });
    }

    fn toggle_shortcut(self) {
        if !self.preferences.get_untracked().global_shortcut {
            self.enable_shortcut();
        } else if self.save(|settings| settings.global_shortcut = false) {
            desktop::unregister_global_shortcut(SHORTCUT);
            self.shortcut.set(Some(false));
        }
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
        let server_only = self.options.with(|o| o.server_only);
        if !server_only {
            self.workspace_actions(&mut items);
        }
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
        if !server_only {
            self.workspace_preferences(&mut items);
        }
        items.push(MenuItem::separator());
        let quit = if server_only { "Quit Tray" } else { "Quit mpx" };
        items.push(MenuItem::new(quit).on_select(desktop::quit));
        desktop::set_tray(
            desktop::tray()
                .icon(icon(running.is_some()))
                .tooltip(title)
                .menu(items),
        );
    }

    fn workspace_actions(self, items: &mut Vec<MenuItem>) {
        items.push(MenuItem::new("Open Workspace").on_select(move || self.show()));
        if let Some(item) = self.alerts.menu(self.windows) {
            items.push(item);
        }
        items.push(MenuItem::new("Quick Terminal").on_select(move || self.toggle_quick()));
        if self.windows.last().is_some() {
            items.push(MenuItem::new("New Window").on_select(move || self.new_window()));
        }
        for (title, page) in [
            ("Manage Local Server…", crate::theme::Page::Server),
            ("Settings…", crate::theme::Page::Interface),
        ] {
            items.push(MenuItem::new(title).on_select(move || {
                let id = self
                    .windows
                    .last()
                    .map_or_else(|| "main".into(), |w| w.id().to_owned());
                self.open_settings.set(Some((id, page)));
                self.show();
            }));
        }
        items.push(MenuItem::separator());
    }

    fn workspace_preferences(self, items: &mut Vec<MenuItem>) {
        let background = if cfg!(target_os = "macos") {
            "Start in Menu Bar"
        } else {
            "Start in Tray"
        };
        let preferences = self.preferences.get();
        items.push(
            MenuItem::new(background)
                .checked(preferences.start_hidden)
                .on_select(move || {
                    self.save(|s| s.start_hidden = !s.start_hidden);
                }),
        );
        let shortcut = if cfg!(target_os = "macos") {
            "Global Shortcut · ⌃⌘M"
        } else {
            "Global Shortcut · Ctrl+Alt+M"
        };
        items.push(
            MenuItem::new(shortcut)
                .checked(preferences.global_shortcut)
                .disabled(self.shortcut.get().is_none())
                .on_select(move || self.toggle_shortcut()),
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

// The split terminal doubles as a status indicator. An open circle remains
// distinguishable from the solid one in a monochrome macOS menu bar.
fn icon(running: bool) -> ImageSrc {
    let fill = if running { "#77dfc0" } else { "none" };
    ImageSrc::svg_markup(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#77dfc0" stroke-width="2" stroke-linejoin="round" stroke-linecap="round">
        <path d="M13 20H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v6M14 4v9M6 9l3 3-3 3"/>
        <circle cx="19" cy="18" r="3" fill="{fill}"/></svg>"##
    ))
}

pub(crate) fn controls() -> Option<View> {
    use crate::{controls::*, theme::dialog::switch};
    let app = use_context::<App>()?;
    Some(
        view()
            .gap(px(6.))
            .child(
                switch(
                    "Start at Login",
                    move || app.login.get() == Some(true),
                    move || {
                        if let Some(enabled) = app.login.get_untracked() {
                            app.toggle_login(!enabled)
                        }
                    },
                )
                .disabled(move || app.login.get().is_none()),
            )
            .child(switch(
                "Show window on launch",
                move || !app.preferences.get().start_hidden,
                move || {
                    app.save(|p| p.start_hidden = !p.start_hidden);
                },
            ))
            .child(
                switch(
                    if apple_keys() {
                        "Global shortcut · ⌃⌘M"
                    } else {
                        "Global shortcut · Ctrl+Alt+M"
                    },
                    move || app.preferences.get().global_shortcut,
                    move || app.toggle_shortcut(),
                )
                .disabled(move || app.shortcut.get().is_none()),
            )
            .child(
                text(move || app.notice.get())
                    .text_color(paint(MUTED))
                    .text_size(px(12.)),
            ),
    )
}

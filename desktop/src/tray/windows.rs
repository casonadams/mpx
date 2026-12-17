//! Every window owns one attachment. Only device settings, login and the
//! tray belong to the app. The most recently focused window owns the menu.
use super::*;
use crate::state::Device;
use mpx::rex::workspace::{Identity, LayoutSelection};

#[derive(Clone)]
pub(crate) struct TearOff {
    pub host: String,
    pub pin: Identity,
    pub selection: Box<LayoutSelection>,
}

#[derive(Clone, Copy)]
pub(super) struct Windows {
    pub main: Signal<bool>,
    pub(super) viewers: Signal<Vec<WindowRef>>,
    serial: Stored<u64>,
    device: Stored<Option<Device>>,
    content: Stored<Box<dyn Fn() -> AnyElement>>,
}

impl Windows {
    pub(super) fn new<E: IntoElement>(open: bool, content: impl Fn() -> E + 'static) -> Self {
        Self {
            main: signal(open),
            viewers: signal_with(Vec::new(), SignalEquals::Never),
            serial: stored(0),
            device: stored(None),
            content: stored(Box::new(move || content().into_element())),
        }
    }

    pub(super) fn last(self) -> Option<WindowRef> {
        self.viewers
            .with(|v| v.iter().rev().find(|w| w.id() != quick::ID).cloned())
    }

    fn activate(self, window: WindowRef) {
        if self
            .viewers
            .with_untracked(|v| v.last().is_some_and(|w| w.id() == window.id()))
        {
            return;
        }
        self.viewers.update(|v| {
            v.retain(|w| w.id() != window.id());
            v.push(window);
        });
    }
}

impl App {
    pub(crate) fn device(self, options: &crate::AppOptions) -> (Device, String) {
        if let Some(existing) = self.windows.device.get() {
            return (existing, String::new());
        }
        let (device, error) = self.root.run(|| Device::load(options));
        self.windows.device.replace(Some(device));
        (device, error)
    }

    pub(crate) fn watch_settings(self, ui: crate::state::Ui) {
        let window = desktop::current_window();
        effect(move || {
            if let Some((id, page)) = self.open_settings.get()
                && id == window.id()
            {
                self.open_settings.set(None);
                let old = ui.panel.get_untracked();
                if old == crate::state::Panel::None
                    || (page == crate::theme::Page::Server
                        && matches!(old, crate::state::Panel::Settings(_)))
                {
                    ui.open(crate::state::Panel::Settings(page));
                }
            }
        });
    }

    pub(crate) fn owns_menu(self, id: &str) -> bool {
        self.windows
            .viewers
            .with(|v| v.last().is_some_and(|w| w.id() == id))
    }

    pub(super) fn viewer(self, id: String) -> desktop::Window {
        self.viewer_for(id, None)
    }

    fn viewer_for(self, id: String, initial: Option<TearOff>) -> desktop::Window {
        let windows = self.windows;
        let initial = std::cell::Cell::new(initial);
        desktop::window()
            .id(id.clone())
            .title("mpx".to_string())
            .default_size(size(px(1180.), px(752.)))
            .on_open_change(move |_| {
                windows.viewers.update(|v| v.retain(|w| w.id() != id));
                self.alerts.remove(&id);
                if id == "main" {
                    windows.main.set(false);
                }
                if windows.viewers.with_untracked(Vec::is_empty) && apple_keys() {
                    // Application menus outlive their handler's owner.
                    desktop::set_application_menu(None);
                }
            })
            .content(move || {
                let window = desktop::current_window();
                windows.activate(window.clone());
                let focused = window.clone();
                window.on_focus_change(move |active| {
                    if active {
                        windows.activate(focused.clone())
                    } else if focused.id() == quick::ID && !self.keep_quick_open() {
                        focused.hide();
                    }
                });
                provide_context(self);
                if let Some(transfer) = initial.take() {
                    provide_context(transfer);
                }
                windows.content.with(|content| content())
            })
    }

    pub(super) fn main_window(self) -> desktop::Window {
        self.viewer("main".into())
            .restore_bounds(true)
            .open(self.windows.main)
    }

    pub(crate) fn new_window(self) {
        if let Err(error) = self.open_workspace(None) {
            self.notice.set(error);
        }
    }

    pub(crate) fn open_workspace(self, initial: Option<TearOff>) -> Result<(), String> {
        let next = self.windows.serial.get() + 1;
        self.windows.serial.replace(next);
        desktop::open_window(self.viewer_for(format!("workspace-{next}"), initial))
            .map(|_| ())
            .ok_or_else(|| "Could not open a new window.".into())
    }
}

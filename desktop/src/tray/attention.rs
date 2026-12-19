//! Unseen program reports are shared by this app's viewers. The same tab in
//! two windows counts once. Seeing it in either window clears the badge.
use super::*;
use crate::{
    navigation::Jump,
    state::{Panel, Ui},
    theme::Notifications,
};
use mpx::rex::workspace::{Board, Progress};
use std::collections::{BTreeMap, BTreeSet};
mod banners;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Tab {
    host: String,
    server: String,
    session: String,
    tab: String,
}

impl Tab {
    fn new(b: &Board, id: &str) -> Self {
        Self {
            host: b.identity.host.clone(),
            server: b.identity.instance.clone(),
            session: b.identity.session.clone(),
            tab: id.into(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Alert {
    state: Progress,
    pane: String,
    message: String,
}

#[derive(Default)]
struct Snapshot {
    visible: Option<Tab>,
    reports: BTreeMap<Tab, Alert>,
}

impl Snapshot {
    fn read(ui: Ui, prefs: Notifications, focused: bool) -> Self {
        ui.board.with(|b| {
            let mut snapshot = Self::default();
            if focused && !b.active.is_empty() {
                snapshot.visible = Some(Tab::new(b, &b.active));
            }
            if b.reports.is_empty() {
                return snapshot;
            }
            for p in &b.locations {
                let Some(report) = b.reports.get(&p.item.id) else {
                    continue;
                };
                if matches!(report.state, Progress::Working | Progress::Idle)
                    || !prefs.enabled(report.state)
                    || ui.mark_in(&b.identity.session, &p.window, true)
                {
                    continue;
                }
                let next = Alert {
                    state: report.state,
                    pane: p.item.id.clone(),
                    message: report.text.clone(),
                };
                let key = Tab::new(b, &p.window);
                if snapshot.reports.get(&key).is_none_or(|old| next < *old) {
                    snapshot.reports.insert(key, next);
                }
            }
            snapshot
        })
    }
}

#[derive(Default)]
struct Inbox {
    viewers: BTreeMap<String, Snapshot>,
    unseen: BTreeSet<Tab>,
}

impl Inbox {
    fn prune(&mut self) {
        self.unseen.retain(|tab| {
            !self
                .viewers
                .values()
                .any(|s| s.visible.as_ref() == Some(tab))
                && self.viewers.values().any(|s| s.reports.contains_key(tab))
        });
    }

    fn update(&mut self, id: &str, next: Snapshot) -> Option<(Tab, Alert)> {
        let mut new = Vec::new();
        for (key, report) in &next.reports {
            if !self
                .viewers
                .values()
                .any(|s| s.reports.get(key) == Some(report))
            {
                self.unseen.insert(key.clone());
                new.push((key.clone(), report.clone()));
            }
        }
        self.viewers.insert(id.to_owned(), next);
        self.prune();
        new.into_iter()
            .filter(|(key, _)| self.unseen.contains(key))
            .min_by_key(|(_, report)| report.state)
    }

    fn target(&self) -> Option<Target> {
        self.viewers
            .iter()
            .flat_map(|(viewer, snapshot)| {
                snapshot.reports.iter().filter_map(move |(tab, alert)| {
                    self.unseen
                        .contains(tab)
                        .then_some((alert.state, viewer, tab, &alert.pane))
                })
            })
            .min()
            .map(|(_, viewer, tab, pane)| Target {
                viewer: viewer.clone(),
                tab: tab.clone(),
                pane: pane.clone(),
            })
    }
}

#[derive(Clone, PartialEq)]
struct Target {
    viewer: String,
    tab: Tab,
    pane: String,
}

impl Target {
    fn exists(&self, board: &Board) -> bool {
        Tab::new(board, &self.tab.tab) == self.tab
            && (board
                .locations
                .iter()
                .any(|p| p.window == self.tab.tab && p.item.id == self.pane)
                || (board.active == self.tab.tab
                    && board.panes.iter().any(|p| p.item.id == self.pane)))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Alerts {
    inbox: Stored<Inbox>,
    banners: banners::Banners,
    count: Signal<usize>,
    badge: Signal<usize>,
    sounds: Stored<BTreeMap<&'static str, Sound>>,
    request: Signal<Option<Target>>,
}

impl Alerts {
    pub(super) fn new() -> Self {
        Self {
            inbox: stored(Default::default()),
            banners: banners::Banners::new(),
            count: signal(0),
            badge: signal(0),
            sounds: stored(BTreeMap::new()),
            request: signal(None),
        }
    }

    fn publish(self, badge: bool) {
        let count = self.inbox.with(|inbox| inbox.unseen.len());
        self.count.set(count);
        let show = if badge { count } else { 0 };
        if self.badge.get_untracked() != show {
            self.badge.set(show);
            if apple_keys() {
                set_badge(u32::try_from(show).unwrap_or(u32::MAX));
            }
        }
    }

    fn play(self, state: Progress, volume: u8) {
        let name = match state {
            Progress::Error => "Basso",
            Progress::Done => "Glass",
            _ => "Tink",
        };
        let volume = f32::from(volume.min(100)) / 100.;
        if let Some(sound) = self.sounds.with(|cache| cache.get(name).cloned()) {
            sound.play(volume, 1.);
            return;
        }
        spawn(async move {
            if audio_available().await
                && let Ok(sound) =
                    load_sound(format!("file:///System/Library/Sounds/{name}.aiff")).await
            {
                sound.play(volume, 1.);
                // Dropping the last handle would stop playback immediately.
                self.sounds.with(|cache| cache.insert(name, sound));
            }
        });
    }

    pub(super) fn remove(self, id: &str) {
        self.banners.remove(id);
        self.clear_reports(id);
    }

    fn clear_reports(self, id: &str) {
        self.inbox.with(|inbox| {
            inbox.viewers.remove(id);
            inbox.prune();
        });
        self.publish(self.badge.get_untracked() > 0);
    }

    fn visit(self, windows: windows::Windows, target: Target) {
        if let Some(window) = windows
            .viewers
            .with_untracked(|v| v.iter().find(|w| w.id() == target.viewer).cloned())
        {
            self.request.set(Some(target));
            window.focus();
        }
    }

    pub(super) fn menu(self, windows: windows::Windows) -> Option<MenuItem> {
        let n = self.count.get();
        if n == 0 {
            return None;
        }
        let label = if n == 1 {
            "View Activity · 1 tab".into()
        } else {
            format!("View Activity · {n} tabs")
        };
        Some(MenuItem::new(label).on_select(move || {
            let Some(target) = self.inbox.with(|inbox| inbox.target()) else {
                return;
            };
            self.visit(windows, target);
        }))
    }
}

impl App {
    pub(super) fn listen_for_banners(self) {
        if apple_keys() {
            let alerts = self.alerts;
            spawn(async move {
                loop {
                    let id = next_notification_press().await;
                    if let Some(target) = alerts.banners.take(&id) {
                        alerts.visit(self.windows, target);
                    }
                }
            });
        }
    }

    pub(crate) fn watch_activity(self, ui: Ui) {
        let alerts = self.alerts;
        let window = desktop::current_window();
        let id = window.id().to_owned();
        effect(move || {
            let Some(target) = alerts.request.get().filter(|t| t.viewer == id) else {
                return;
            };
            alerts.request.set(None);
            if ui.panel.get_untracked() != Panel::None
                || !ui.board.with_untracked(|b| target.exists(b))
            {
                return;
            }
            ui.jump(Jump {
                session: target.tab.session,
                tab: target.tab.tab,
                pane: Some(target.pane),
            });
        });
        let settings = computed(move || ui.settings.with(|s| s.notifications));
        let seen = stored(None);
        effect(move || {
            let prefs = settings.get();
            let id = window.id();
            if !ui.connected()
                || !(prefs.attention
                    || prefs.badge
                    || prefs.sounds
                    || prefs.system
                    || prefs.terminal)
            {
                alerts.remove(id);
                return;
            }
            let focused = window.state().is_some_and(|s| s.focused && s.visible);
            let background = !focused
                && !self.windows.viewers.with(|windows| {
                    windows
                        .iter()
                        .any(|w| w.state().is_some_and(|s| s.focused && s.visible))
                });
            alerts.banners.reconcile(ui, id, prefs);
            if prefs.terminal {
                alerts.banners.notice(ui, id, prefs, background, seen);
            }
            if !(prefs.attention || prefs.badge || prefs.sounds || prefs.system) {
                alerts.clear_reports(id);
                return;
            }
            let snapshot = Snapshot::read(ui, prefs, focused);
            let alert = alerts.inbox.with(|inbox| inbox.update(id, snapshot));
            alerts.publish(prefs.badge);
            let Some((tab, report)) = alert else { return };
            let state = report.state;
            if prefs.system && background {
                alerts.banners.activity(id, tab, report, prefs.previews);
            }
            if prefs.attention && background {
                window.request_attention(false);
            }
            if apple_keys() && prefs.sounds && prefs.volume > 0 {
                alerts.play(state, prefs.volume);
            }
        });
    }
}

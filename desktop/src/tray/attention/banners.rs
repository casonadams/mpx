//! Only the local viewer can opt in to Notification Center. Keep one recent
//! banner per source. A press can only select an existing, attached pane.
use super::*;
use nsh_core::notifications::Notification;
use std::time::{Instant, SystemTime};

struct Delivery {
    id: String,
    target: Target,
    sent: Instant,
    preview: bool,
}

#[derive(Clone, Copy)]
struct Channel(Stored<Option<Delivery>>);

impl Channel {
    fn clear(self, matches: impl FnOnce(&Delivery) -> bool) -> Option<Target> {
        let old = self.0.with(|slot| {
            if slot.as_ref().is_some_and(matches) {
                slot.take()
            } else {
                None
            }
        })?;
        close_notification(old.id);
        Some(old.target)
    }

    fn send(self, target: Target, title: &str, preview: bool, text: &str) {
        if !apple_keys()
            || self.0.with(|slot| {
                slot.as_ref()
                    .is_some_and(|last| last.sent.elapsed() < Duration::from_secs(3))
            })
        {
            return;
        }
        self.clear(|_| true);
        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let id = format!("mpx-{}-{}", std::process::id(), time.as_nanos());
        // Never put a server-supplied name in the title or identifier. A
        // locked screen can display the body even with the workspace hidden.
        let body = if preview {
            text
        } else {
            "Open the reporting pane in mpx."
        };
        let note = Notification::new(&id, title, body).silent(true);
        self.0.replace(Some(Delivery {
            id: id.clone(),
            target,
            sent: Instant::now(),
            preview,
        }));
        let shown = show_notification(note);
        spawn(async move {
            if !shown.await {
                self.clear(|delivery| delivery.id == id);
            }
        });
    }
}

#[derive(Clone, Copy)]
pub(super) struct Banners {
    program: Channel,
    terminal: Channel,
}

impl Banners {
    pub(super) fn new() -> Self {
        Self {
            program: Channel(stored(None)),
            terminal: Channel(stored(None)),
        }
    }

    pub(super) fn take(self, id: &str) -> Option<Target> {
        self.program
            .clear(|b| b.id == id)
            .or_else(|| self.terminal.clear(|b| b.id == id))
    }

    pub(super) fn remove(self, viewer: &str) {
        for channel in [self.program, self.terminal] {
            channel.clear(|b| b.target.viewer == viewer);
        }
    }

    pub(super) fn reconcile(self, ui: Ui, viewer: &str, prefs: Notifications) {
        for (channel, enabled) in [
            (self.program, prefs.system),
            (self.terminal, prefs.terminal),
        ] {
            channel.clear(|banner| {
                let target = &banner.target;
                target.viewer == viewer
                    && (!enabled
                        || (banner.preview && !prefs.previews)
                        || ui.mark_in(&target.tab.session, &target.tab.tab, true)
                        || !ui.board.with(|b| target.exists(b)))
            });
        }
    }

    pub(super) fn activity(self, viewer: &str, tab: Tab, alert: Alert, previews: bool) {
        let title = match alert.state {
            Progress::Blocked | Progress::Paused => "A program needs attention",
            Progress::Error => "A program reported an error",
            Progress::Done => "A program finished",
            Progress::Working | Progress::Idle => return,
        };
        let target = Target {
            viewer: viewer.into(),
            tab,
            pane: alert.pane,
        };
        self.program.send(target, title, previews, &alert.message);
    }

    pub(super) fn notice(
        self,
        ui: Ui,
        viewer: &str,
        prefs: Notifications,
        background: bool,
        seen: Stored<Option<Instant>>,
    ) {
        ui.board.with(|b| {
            let Some(notice) = &b.notice else { return };
            if seen.replace(Some(notice.until)) == Some(notice.until)
                || !background
                || notice.bell
                || notice.until <= Instant::now()
                || ui.mark_in(&b.identity.session, &b.active, true)
            {
                return;
            }
            let target = Target {
                viewer: viewer.into(),
                tab: Tab::new(b, &b.active),
                pane: notice.block.clone(),
            };
            if target.exists(b) {
                self.terminal
                    .send(target, "Terminal message", prefs.previews, &notice.text);
            }
        });
    }
}

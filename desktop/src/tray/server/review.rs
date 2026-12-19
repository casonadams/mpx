//! Only a user-initiated review enumerates local sessions. Recheck the
//! reviewed IDs on the same connection that will send the stop request.
use super::*;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub(super) server: Running,
    pub(super) restart: bool,
    sessions: Vec<(String, String)>,
}

impl Review {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.sessions.iter().map(|(_, name)| name.as_str())
    }

    /// Prepare the confirmation without attaching, starting or stopping.
    pub async fn prepare(
        local: &Endpoint,
        expected: Running,
        restart: bool,
    ) -> Result<Self, String> {
        let mut control = open(local, false).await?.ok_or(CHANGED)?;
        let result = async {
            let server = inspect(&mut control, local).await?;
            if server != expected {
                return Err(CHANGED.into());
            }
            Self::read(&mut control, local, server, restart).await
        }
        .await;
        control.close().await;
        result
    }

    pub(super) async fn read(
        control: &mut Control,
        local: &Endpoint,
        server: Running,
        restart: bool,
    ) -> Result<Self, String> {
        if restart {
            if !server.restartable {
                return Err("Restart this server with its original launch options.".into());
            }
            Args::default()
                .restart_ready(local, &server.host, false)
                .map_err(|e| e.message)?;
        }
        let list = control
            .call("session.list", json!({}))
            .await
            .map_err(|e| e.message)?;
        let rows = list["sessions"].as_array().ok_or(CHANGED)?;
        if rows.len() as u64 != server.sessions {
            return Err(CHANGED.into());
        }
        let mut sessions = Vec::with_capacity(rows.len());
        for row in rows {
            let id = row["session_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(CHANGED)?;
            let label = row["label"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id);
            sessions.push((id.to_owned(), label.to_owned()));
        }
        sessions.sort_unstable();
        Ok(Self {
            server,
            restart,
            sessions,
        })
    }

    fn confirm_label(&self) -> String {
        if self.restart {
            if self.server.sessions == 0 {
                "Disconnect Clients and Restart".into()
            } else {
                format!("Restart and End {}", sessions(self.server.sessions))
            }
        } else {
            self.server.stop_label()
        }
    }
}

impl App {
    pub(in crate::tray) fn restart_item(
        self,
        server: &Running,
        busy: bool,
    ) -> Option<super::super::MenuItem> {
        use super::super::{MenuItem, short};
        if !server.restartable {
            return None;
        }
        let expected = server.clone();
        let action = match self.restart_review.get() {
            Some(plan) if plan.server == *server => {
                let mut items =
                    vec![MenuItem::new("Disconnects all devices and ends sessions").disabled(true)];
                items.extend(plan.names().map(|name| {
                    MenuItem::new(short(&name.escape_debug().to_string())).disabled(true)
                }));
                items.push(
                    MenuItem::new(plan.confirm_label())
                        .destructive(true)
                        .on_select(move || {
                            if self.restart_review.get_untracked().as_ref() == Some(&plan) {
                                self.run(Request::Confirmed(plan.clone()));
                            }
                        }),
                );
                items.push(
                    MenuItem::new("Cancel Restart")
                        .on_select(move || self.restart_review.set(None)),
                );
                return Some(MenuItem::submenu("Confirm Restart", items).disabled(busy));
            }
            _ => MenuItem::new("Review Restart…")
                .disabled(busy)
                .on_select(move || {
                    if self.busy.get_untracked() {
                        return;
                    }
                    let server = expected.clone();
                    let local = self.options.with(|o| o.local.clone());
                    self.busy.set(true);
                    self.notice.set(String::new());
                    self.root.run(move || {
                        spawn(async move {
                            let task = crate::state::runtime()
                                .spawn(async move { Review::prepare(&local, server, true).await });
                            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
                            match result {
                                Ok(plan) => self.restart_review.set(Some(plan)),
                                Err(err) => self.notice.set(err),
                            }
                            self.busy.set(false);
                        });
                    });
                }),
        };
        Some(action)
    }

    pub(super) fn review_server(
        self,
        server: Running,
        restart: bool,
        pending: Signal<Option<(Running, bool)>>,
    ) -> View {
        let local = self.options.with(|o| o.local.clone());
        let review = signal(None);
        spawn(async move {
            let task = crate::state::runtime()
                .spawn(async move { Review::prepare(&local, server, restart).await });
            review.set(Some(task.await.unwrap_or_else(|e| Err(e.to_string()))));
        });
        let warning = "All devices will disconnect and running sessions will end.";
        view()
            .gap(px(8.))
            .child(text(warning).text_size(px(13.)).text_color(paint(DANGER)))
            .child(dynamic(move || {
                let mut summary = view().gap(px(6.));
                let cancel = button("Cancel", false, move || pending.set(None));
                let mut actions = view()
                    .items_start()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(cancel);
                match review.get() {
                    Some(Ok(plan)) => {
                        if restart {
                            let hint = "mpx will start a new server with this app’s environment. Reopen Local after it starts.";
                            summary = summary.child(text(hint).text_size(px(13.)).text_color(paint(TEXT)));
                        }
                        for name in plan.names() {
                            let name = if crate::controls::displayable_path(name) {
                                name.to_owned()
                            } else {
                                name.escape_debug().to_string()
                            };
                            summary = summary.child(text(name).text_size(px(13.)).text_color(paint(TEXT)));
                        }
                        let apply = button(plan.confirm_label(), true, move || {
                            let current = pending.with_untracked(|action| {
                                action.as_ref().is_some_and(|(s, r)| *s == plan.server && *r == plan.restart)
                            });
                            if current {
                                pending.set(None);
                                self.run(Request::Confirmed(plan.clone()));
                            }
                        });
                        actions = actions.child(apply.bg(paint(DANGER)));
                    }
                    Some(Err(message)) => {
                        summary = summary.child(text(message).text_size(px(13.)).text_color(paint(DANGER)));
                    }
                    None => {
                        let loading = text("Checking local sessions…").text_size(px(13.));
                        summary = summary.child(loading.text_color(paint(MUTED)));
                    }
                }
                summary.child(actions)
            }))
    }
}

/// Wait for the old host to finish saving. Poll its lease, never the
/// listener, which might be socket-activated.
pub(super) async fn restart(local: &Endpoint, old: &Running) -> Result<Option<Running>, String> {
    let args = Args::default();
    let wait = async {
        while !args
            .restart_ready(local, &old.host, true)
            .map_err(|e| e.message)?
        {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        Ok::<_, String>(())
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .map_err(|_| "Still waiting for the server to stop. Refresh and start manually.")??;
    let current = execute(local, Request::Start).await?.ok_or(CHANGED)?;
    if current.instance == old.instance || current.host != old.host {
        return Err(CHANGED.into());
    }
    Ok(Some(current))
}

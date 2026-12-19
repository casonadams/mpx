//! Routes actor messages to their handlers. A request is answered here, and the hooks it caused
//! fire here: the layout changed, a window or pane was made, or a client selected one.

use std::time::Instant;

use super::answer::{connection_only, reply, unit};
use super::{Origin, Reply, Session, SessionMsg, configure_workspace, is_output};
use crate::config::Config;
use crate::node::now_ms;
use crate::node::pane::PaneNotice;
use crate::protocol::{
    BufferRequest, ClientRequest, EnvEntry, NodeRequest, PaneRequest, Request, Response,
    SessionInfo, SessionRequest, StreamEvent, WindowRequest,
};

impl Session {
    pub(super) async fn handle(&mut self, msg: SessionMsg) {
        // Window events follow from what the message can change. A hook's own requests fire none.
        let tracked = match &msg {
            SessionMsg::Req {
                origin: Origin::Client,
                req,
                ..
            } => !is_read_only(req),
            SessionMsg::Kill { .. }
            | SessionMsg::Exchange(_)
            | SessionMsg::KillWindow { .. }
            | SessionMsg::Notice(PaneNotice::Exited { .. }) => true,
            _ => false,
        };
        let before = if tracked { self.link_ids() } else { None };
        self.dispatch(msg).await;
        if let Some(before) = before {
            self.window_events(before);
        }
    }

    async fn dispatch(&mut self, msg: SessionMsg) {
        match msg {
            SessionMsg::Req { req, origin, reply } => self.serve(*req, origin, reply).await,
            SessionMsg::Exchange(exchange) => self.exchange(*exchange).await,
            SessionMsg::Lookup { target, reply } => {
                let _ = reply.send(self.handle_of(&target));
            }
            SessionMsg::PinResize { target, pin, reply } => {
                let _ = reply.send(self.pin_resize(&target, pin).await);
            }
            SessionMsg::ReleaseResize {
                target,
                owner,
                reply,
            } => {
                let _ = reply.send(self.release_resize(&target, &owner).await);
            }
            #[cfg(unix)]
            SessionMsg::DirectKeys { keys, reply } => {
                let _ = reply.send(self.direct_keys(*keys).await);
            }
            SessionMsg::Kill {
                target,
                origin,
                reply,
            } => self.kill_msg(&target, origin, reply),
            SessionMsg::KillWindow { index, reply } => {
                let result = self.kill_window(index);
                self.schedule_save();
                let _ = reply.send(result);
            }
            SessionMsg::Shutdown { reply } => {
                let stops = self.shutdown().await;
                let _ = reply.send(stops);
            }
            SessionMsg::Subscribe { sub, sink, reply } => {
                self.subscribe(sub, sink);
                let _ = reply.send(());
            }
            SessionMsg::SubscribeNode {
                name,
                since,
                sink,
                reply,
            } => {
                let _ = reply.send(self.subscribe_node(name, since, sink));
            }
            SessionMsg::IdemBegin { key, reply } => {
                let claim = self.idem.begin(&key, Instant::now());
                let _ = reply.send(claim);
            }
            SessionMsg::IdemFinish { key, value } => {
                self.idem.finish(&key, *value, Instant::now());
            }
            SessionMsg::IdemAbandon { key } => self.idem.abandon(&key),
            SessionMsg::Notice(notice) => self.notice(notice),
            SessionMsg::Hook(msg) => self.hook(msg).await,
        }
    }

    fn notice(&mut self, notice: PaneNotice) {
        if is_output(&notice) {
            self.pacing.relay().sent(now_ms());
        }
        match notice {
            PaneNotice::Event(event) => self.pane_event(event),
            PaneNotice::Exited { name, id, code } => self.pane_exited(name, id, code),
        }
    }

    async fn serve(&mut self, req: Request, origin: Origin, reply: Reply<Response>) {
        let mutates = !is_read_only(&req);
        let made = match req {
            Request::Pane(PaneRequest::Split(_)) => Some("after-split-window"),
            Request::Window(WindowRequest::New(_)) => Some("after-new-window"),
            _ => None,
        };
        // Creation commits a fresh pane ID exactly when placement
        // succeeds. Other changes need a comparison only for listeners.
        let pane = self.next_pane_id;
        let before =
            (mutates && made.is_none() && !self.filters.is_empty()).then(|| self.workspace.clone());
        let selected = (origin == Origin::Client && selects(&req))
            .then(|| (self.workspace.active_idx, self.active_pane()));
        let resp = self.request(req).await;
        if mutates {
            self.schedule_save();
        }
        if (made.is_some() && pane != self.next_pane_id)
            || before.is_some_and(|before| before != self.workspace)
        {
            self.fanout(StreamEvent::Layout);
        }
        if origin == Origin::Client && !matches!(resp, Response::Error(_)) {
            if let (Some(event), Response::Node(info)) = (made, &resp) {
                self.fire(event, Some(info.name.clone()));
            }
            if let Some((window, pane)) = selected {
                self.fire_selection(window, pane);
            }
        }
        let _ = reply.send(resp);
    }

    async fn request(&mut self, req: Request) -> Response {
        match req {
            Request::Ping => Response::Pong,
            Request::Info => Response::Session(self.session_info()),
            Request::Restore => self.restore().await,
            Request::Node(req) => self.node_request(req).await,
            Request::Pane(req) => self.pane_request(req).await,
            Request::Window(req) => self.window_request(req).await,
            Request::Buffer(req) => self.buffer_request(req).await,
            Request::Session(req) => self.session_request(req).await,
            Request::Script(req) => self.script_request(req).await,
            Request::Client(req) => self.client_request(req),
            Request::Shutdown
            | Request::Idempotent { .. }
            | Request::Subscribe { .. }
            | Request::DirectRender(_)
            | Request::DirectKeys { .. }
            | Request::StopDirectRender => connection_only(),
        }
    }

    /// The session's own state: name, config, key bindings, environment and size.
    async fn session_request(&mut self, req: SessionRequest) -> Response {
        match req {
            SessionRequest::Tree => self.tree(),
            SessionRequest::Order { link, before } => unit(self.workspace.order_link(link, before)),
            SessionRequest::Edit(edit) => match self.edit(*edit).await {
                Ok(()) => self.tree(),
                Err(e) => Response::Error(e),
            },
            SessionRequest::SetBorder {
                before,
                after,
                direction,
                ratio,
                reverse,
            } => {
                let names = self
                    .target_name(&before)
                    .and_then(|a| self.target_name(&after).map(|b| (a, b)));
                unit(names.and_then(|(a, b)| {
                    self.workspace.set_border(&a, &b, direction, ratio, reverse)
                }))
            }
            SessionRequest::Rename { name } => {
                self.session = name.clone();
                self.workspace.name = name;
                self.schedule_save();
                Response::Ok
            }
            SessionRequest::ReloadConfig { path } => reply(
                Config::load_at(path.as_deref().map(std::path::Path::new)),
                |config| {
                    configure_workspace(&mut self.workspace, &config);
                    self.config = config;
                    self.sync_relay();
                    Response::Ok
                },
            ),
            SessionRequest::SetBinding { name, line } => {
                self.stores.set_binding(name, line);
                self.fanout(StreamEvent::Bindings);
                Response::Ok
            }
            SessionRequest::GetBindings => Response::Bindings(self.stores.bindings()),
            SessionRequest::SetEnvironment { name, change } => {
                unit(self.stores.set_environment(name, change))
            }
            SessionRequest::ShowEnvironment { name } => {
                show_environment(self.stores.environment(), name.as_deref())
            }
            SessionRequest::Layout { width, height } => self.layout(width, height).await,
        }
    }

    fn session_info(&self) -> SessionInfo {
        SessionInfo {
            name: self.session.clone(),
            endpoint: self.endpoint.clone(),
            pid: std::process::id(),
            created_ms: self.created_ms,
            windows: self.workspace.links.len(),
            panes: self.workspace.pane_count(),
            restored_ms: self.restored_ms,
            protocol: crate::protocol::PROTOCOL,
        }
    }
}

fn show_environment(entries: Vec<EnvEntry>, name: Option<&str>) -> Response {
    match name {
        None => Response::Environment(entries),
        Some(name) => match entries.into_iter().find(|e| e.name == name) {
            Some(entry) => Response::Environment(vec![entry]),
            None => Response::Error(format!("unknown variable: {name}")),
        },
    }
}

fn is_read_only(req: &Request) -> bool {
    matches!(
        req,
        Request::Ping
            | Request::Info
            | Request::Node(
                NodeRequest::List
                    | NodeRequest::Logs { .. }
                    | NodeRequest::Screen { .. }
                    | NodeRequest::Keyframe { .. }
                    | NodeRequest::TerminalSnapshot { .. }
                    | NodeRequest::Terminal { .. }
                    | NodeRequest::Status { .. }
                    | NodeRequest::Cwd { .. }
                    | NodeRequest::Send { .. }
                    | NodeRequest::SendBytes { .. }
                    | NodeRequest::SendPhysical { .. }
                    | NodeRequest::SendKeys { .. }
                    | NodeRequest::Paste { .. }
                    | NodeRequest::Resize { .. }
                    | NodeRequest::Capture { .. }
            )
            | Request::Buffer(
                BufferRequest::Set { .. }
                    | BufferRequest::Get { .. }
                    | BufferRequest::List
                    | BufferRequest::Delete { .. }
                    | BufferRequest::Rename { .. }
                    | BufferRequest::Paste(..)
            )
            | Request::Session(
                SessionRequest::SetBinding { .. }
                    | SessionRequest::Tree
                    | SessionRequest::GetBindings
                    | SessionRequest::ShowEnvironment { .. }
                    | SessionRequest::Layout { .. }
            )
            | Request::Client(
                ClientRequest::List
                    | ClientRequest::Detach { .. }
                    | ClientRequest::Activity { .. }
                    | ClientRequest::Resized { .. }
                    | ClientRequest::Refresh { .. }
                    | ClientRequest::Command { .. }
            )
    )
}

/// Requests that select a window or a pane: they fire the selection hooks when they change it.
fn selects(req: &Request) -> bool {
    matches!(
        req,
        Request::Pane(
            PaneRequest::Focus { .. } | PaneRequest::FocusNext | PaneRequest::FocusLast { .. },
        ) | Request::Window(
            WindowRequest::Next
                | WindowRequest::Prev
                | WindowRequest::Last
                | WindowRequest::Select { .. },
        )
    )
}

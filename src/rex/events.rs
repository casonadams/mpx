//! Announce changes to the public window list once a transaction commits.
//! Multiple native windows can back one set of floating layers.
use super::{host::Host, session::Session};
use indexmap::IndexMap;
use serde_json::json;

#[derive(Default)]
pub(super) struct Windows {
    label: String,
    active: Option<String>,
    names: IndexMap<String, String>,
}

impl Windows {
    pub fn read(session: &Session) -> Self {
        Self {
            label: session.tree.workspace.name.clone(),
            active: session.active_window_id().map(str::to_owned),
            names: session
                .windows()
                .into_iter()
                .map(|link| {
                    let keys = &session.ids.windows[&link.id];
                    (keys.id.clone(), session.window_label(keys).to_owned())
                })
                .collect(),
        }
    }

    pub fn announce(&mut self, next: Self, host: &Host, sid: &str) {
        if self.label != next.label {
            host.event(sid, "session_label_changed", json!({"label":next.label}));
        }
        for id in self.names.keys().filter(|id| !next.names.contains_key(*id)) {
            host.event(sid, "window_closed", json!({"window_id":id}));
        }
        for (id, label) in &next.names {
            let event = match self.names.get(id) {
                Some(prev) if prev == label => continue,
                Some(_) => "window_label_changed",
                None => "window_created",
            };
            host.event(sid, event, json!({"window_id":id,"label":label}));
        }
        if self.active != next.active {
            let mut payload = json!({});
            if let Some(id) = &next.active {
                payload["window_id"] = json!(id);
            }
            host.event(sid, "active_window_changed", payload);
        }
        *self = next;
    }
}

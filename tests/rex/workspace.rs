use mpx::keys::{KeyCode as K, KeyEvent, KeyModifiers as M};
use mpx::rex::workspace::{Board, Command, Divider, Identity, Item, Pane, split, window};
use serde_json::{Value, json};

pub(super) fn reply() -> Value {
    json!({"client_id":"client:A","server_status":{"instance_id":"one","host_id":"studio"},
    "attach_all":{"sessions":[{"label":"dev","session_id":"session:A"}]},
    "selected_session":{"view":{"session_id":"session:A","active_window_id":"window:A","label":"dev","revision":9,
        "windows":[{"window_id":"window:A","label":"editor","focused_block_id":"block:B","layers":[{
            "layout":{"rect":[0,0,1,1],"split":{"split_id":"split:A","direction":"horizontal","ratio":0.6,
                "before":{"rect":[0,0,0.6,1],"block_id":"block:A"},
                "after":{"rect":[0.6,0,0.4,1],"block_id":"block:B"}}},
            "blocks":[{"block_id":"block:A","label":"notes"},{"block_id":"block:B","label":"build","owner":"client:B"}]
        }]}]}}})
}

mod activity;
mod hosts;
mod input;
mod layout;
mod links;
mod panes;
mod upload;
mod viewport;

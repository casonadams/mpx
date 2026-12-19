use mpx::config::Config;
use mpx::keys::{Event, KeyCode as K, KeyEvent, KeyModifiers as M};
use mpx::rex::{
    hosts::Profiles,
    tui::{Action, App, Mode, Phase, region},
    workspace::{Board, Command, Divider, Identity, Item, Pane, split, window},
};
use serde_json::{Value, json};

fn reply() -> Value {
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
mod copy;
mod hosts;
mod input;
mod layout;
mod links;
mod panes;
mod upload;
mod viewport;

pub(super) fn app() -> App {
    let profiles =
        Profiles::parse(br#"{"hosts":[{"label":"studio","endpoints":["edi"]}]}"#).unwrap();
    let mut a = App::new(&Config::default(), profiles, (100, 24)).unwrap();
    let b = Board::bootstrap(&reply(), None).unwrap();
    assert!(a.view("Local", b.clone(), true));
    assert!(!a.view("studio", b, false));
    a
}

pub(super) fn key(a: &mut App, code: K) -> Action {
    a.event(Event::Key(KeyEvent::new(code, M::NONE)))
}

pub(super) fn prefix(a: &mut App, c: char) -> Action {
    a.event(Event::Key(KeyEvent::new(K::Char('b'), M::CONTROL)));
    key(a, K::Char(c))
}

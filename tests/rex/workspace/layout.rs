use super::*;
use mpx::rex::workspace::{LayoutAction::*, Location};

fn two_tabs() -> Board {
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    b.windows.push(Item {
        id: "window:B".into(),
        label: "logs".into(),
    });
    b.locations.push(Location {
        window: "window:B".into(),
        item: Item {
            id: "block:C".into(),
            label: "watch".into(),
        },
    });
    b.sessions.push(Item {
        id: "session:B".into(),
        label: "prod".into(),
    });
    b
}

#[test]
fn close_other_panes_includes_hidden_siblings_but_never_another_tab() {
    let mut b = two_tabs();
    b.zoomed = true;
    b.panes.retain(|p| p.focused);
    assert!(CloseOtherPanes.available(&b));
    let plan = CloseOtherPanes.bind(&b).unwrap();
    assert_eq!(plan.source().label, "build");
    assert_eq!(plan.targets().len(), 1);
    assert_eq!(plan.targets()[0].label, "notes");
    b.revision += 1;
    assert!(plan.submit(&b, "").is_ok());
    b.locations.retain(|p| p.item.label != "notes");
    assert!(!CloseOtherPanes.available(&b));
    assert!(plan.submit(&b, "").is_err());
    assert!(CloseOtherPanes.bind(&b).is_err());
}

#[test]
fn changing_a_tab_while_confirming_cannot_close_a_new_process() {
    let mut b = two_tabs();
    let plan = CloseOtherTabs.bind(&b).unwrap();
    assert_eq!(plan.targets().len(), 1);
    assert_eq!(plan.targets()[0].label, "logs");
    b.locations.last_mut().unwrap().item.id = "replacement".into();
    assert!(plan.submit(&b, "").is_err());
    let plan = CloseOtherTabs.bind(&b).unwrap();
    b.client.push('2');
    assert!(plan.submit(&b, "").is_err());
    b.windows.pop();
    assert!(!CloseOtherTabs.available(&b));
    assert!(CloseOtherTabs.bind(&b).is_err());
}

#[test]
fn only_offered_destinations_on_the_same_connection_can_receive_a_move() {
    let mut b = two_tabs();
    let pane = MovePane.bind(&b).unwrap();
    assert_eq!(pane.targets()[0].label, "logs");
    assert!(pane.submit(&b, "window:A").is_err());
    assert!(pane.submit(&b, "window:B").is_ok());
    let tab = MoveTab.bind(&b).unwrap();
    assert!(tab.submit(&b, "session:A").is_err());
    assert!(tab.submit(&b, "session:B").is_ok());
    b.identity.instance.push('2');
    assert!(pane.submit(&b, "window:B").is_err());
    assert!(tab.submit(&b, "session:B").is_err());
    b.sessions.pop();
    assert!(!MoveTab.available(&b));
    assert!(MoveTab.bind(&b).is_err());
    b.locations.retain(|p| p.window != "window:B");
    assert!(!MovePane.available(&b));
    assert!(MovePane.bind(&b).is_err());
}

#[test]
fn moving_a_specific_pane_uses_the_original_window_and_explicit_block() {
    let b = two_tabs();
    let request = |id: &str| b.perform(&json!({"action":"pane.move_to_new_tab","block_id":id}));
    let Command::Request {
        method,
        session,
        payload,
    } = request("block:A").unwrap()
    else {
        panic!("expected a layout request");
    };
    assert_eq!(method, "session.mpx_break_pane");
    assert_eq!(session, "session:A");
    assert_eq!(payload["window_id"], "window:A");
    assert_eq!(payload["block_id"], "block:A");
    assert!(request("block:C").is_err());
}

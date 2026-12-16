use mpx::rex::workspace::{Board, Edit};
use mpx_gui::balance::{History, manual};
use serde_json::{Value, json};

fn pane(id: &str) -> Value {
    json!({"block_id": id, "rect": [0,0,1,1]})
}

fn split(id: &str, direction: &str, ratio: f32, before: Value, after: Value) -> Value {
    json!({"rect":[0,0,1,1], "split":{"split_id":id,"direction":direction,
         "ratio":ratio, "before":before, "after":after}})
}

fn board(layout: Value) -> Board {
    let blocks: Vec<_> = ["a", "b", "c", "d", "e"]
        .iter()
        .map(|id| json!({"block_id":id}))
        .collect();
    Board::default()
        .with_view(&json!({
            "session_id":"day","active_window_id":"editor",
            "windows":[{"window_id":"editor","focused_block_id":"a",
                "layers":[{"layout":layout,"blocks":blocks}]}]
        }))
        .unwrap()
}

fn edits(v: Vec<Edit<'_>>) -> Vec<(&str, f32)> {
    v.into_iter()
        .map(|edit| {
            let Edit::Resize(d, ratio) = edit else {
                panic!("balancing moved a pane")
            };
            (d.id.as_str(), ratio)
        })
        .collect()
}

fn automatic<'a>(previous: &Board, next: &'a Board) -> Vec<Edit<'a>> {
    History::default().update(previous, next)
}

#[test]
fn consecutive_splits_supersede_pending_resizes_but_a_drag_overrides_them() {
    let two = board(split("ab", "horizontal", 0.5, pane("a"), pane("b")));
    let row = |ratio, tail| {
        board(split(
            "ab",
            "horizontal",
            ratio,
            pane("a"),
            split("bc", "horizontal", 0.5, pane("b"), tail),
        ))
    };
    let three = row(0.5, pane("c"));
    let fourth = || split("cd", "horizontal", 0.5, pane("c"), pane("d"));
    for ratio in [0.5, 1. / 3.] {
        let mut history = History::default();
        assert_eq!(edits(history.update(&two, &three)), [("ab", 1. / 3.)]);
        assert!(history.update(&three, &three).is_empty());
        let four = row(ratio, fourth());
        assert_eq!(
            edits(history.update(&three, &four)),
            [("bc", 1. / 3.), ("ab", 0.25)]
        );
    }
    let mut history = History::default();
    history.update(&two, &three);
    let dragged = row(0.65, pane("c"));
    assert!(history.update(&three, &dragged).is_empty());
    let four = row(0.65, fourth());
    assert_eq!(edits(history.update(&dragged, &four)), [("bc", 1. / 3.)]);
}

#[test]
fn opening_on_either_side_and_closing_a_leading_pane_redivides_the_available_space() {
    for axis in ["horizontal", "vertical"] {
        let two = board(split("ab", axis, 0.5, pane("a"), pane("b")));
        let right = split("bc", axis, 0.5, pane("b"), pane("c"));
        let three = board(split("ab", axis, 0.5, pane("a"), right.clone()));
        assert_eq!(edits(automatic(&two, &three)), [("ab", 1. / 3.)]);
        let three = board(split("ab", axis, 1. / 3., pane("a"), right));
        let left = split("ad", axis, 0.5, pane("a"), pane("d"));
        let four = board(split(
            "ab",
            axis,
            1. / 3.,
            left.clone(),
            split("bc", axis, 0.5, pane("b"), pane("c")),
        ));
        assert_eq!(edits(automatic(&three, &four)), [("ab", 0.5)]);
        let four = board(split(
            "ab",
            axis,
            0.5,
            left.clone(),
            split("bc", axis, 0.5, pane("b"), pane("c")),
        ));
        let closed = board(split("ac", axis, 0.5, left.clone(), pane("c")));
        assert_eq!(edits(automatic(&four, &closed)), [("ac", 2. / 3.)]);
        assert_eq!(
            edits(automatic(
                &two,
                &board(split("ab", axis, 0.5, left, pane("b")))
            )),
            [("ab", 2. / 3.)]
        );
    }
}

#[test]
fn perpendicular_stacks_take_one_column_and_coalesced_splits_balance_inside_out() {
    let two = board(split("ab", "horizontal", 0.5, pane("a"), pane("b")));
    let stack = split("bc", "vertical", 0.5, pane("b"), pane("c"));
    let three = board(split("ab", "horizontal", 0.5, pane("a"), stack.clone()));
    assert!(automatic(&two, &three).is_empty());
    let tail = split("de", "horizontal", 0.5, pane("d"), pane("e"));
    let five = board(split(
        "ab",
        "horizontal",
        0.5,
        pane("a"),
        split("bd", "horizontal", 0.5, stack, tail),
    ));
    assert_eq!(
        edits(automatic(&two, &five)),
        [("bd", 1. / 3.), ("ab", 0.25)]
    );
}

#[test]
fn only_explicit_balance_resets_a_drag_and_it_stays_in_the_focused_layer() {
    let layout = |r| split("ab", "horizontal", r, pane("a"), pane("b"));
    let two = board(layout(0.65));
    let mut three = board(split(
        "ab",
        "horizontal",
        0.65,
        pane("a"),
        split("bc", "horizontal", 0.3, pane("b"), pane("c")),
    ));
    assert!(automatic(&two, &three).is_empty());
    assert!(automatic(&board(layout(0.5)), &three).is_empty());
    assert_eq!(edits(manual(&three)), [("bc", 0.5), ("ab", 1. / 3.)]);
    three.dividers[0].layer = Some(0);
    assert_eq!(edits(manual(&three)), [("ab", 1. / 3.)]);
    three.panes[0].layer = Some(0);
    assert_eq!(edits(manual(&three)), [("bc", 0.5)]);
}

#[test]
fn revisiting_an_existing_layout_or_changing_the_viewer_never_resizes_it() {
    let two = board(split("ab", "vertical", 0.5, pane("a"), pane("b")));
    let three = board(split(
        "ab",
        "vertical",
        0.5,
        pane("a"),
        split("bc", "vertical", 0.5, pane("b"), pane("c")),
    ));
    assert!(automatic(&three, &three).is_empty());
    let mut other = two.clone();
    other.active = "other".into();
    assert!(automatic(&other, &three).is_empty());
    let mut other = two.clone();
    other.identity.session = "night".into();
    assert!(automatic(&other, &three).is_empty());
    let mut other = two.clone();
    other.client = "reconnected".into();
    assert!(automatic(&other, &three).is_empty());
    let mut other = two;
    other.zoomed = true;
    assert!(automatic(&other, &three).is_empty());
}

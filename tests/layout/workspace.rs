use mpx::layout::tree::Direction;
use mpx::layout::{Rect, Workspace};
use mpx::protocol::{LayoutPreset, Side};

fn main_tab_ws() -> Workspace {
    super::tab_with(&["pane1"])
}

fn widths(ws: &Workspace) -> Vec<(String, u16, bool)> {
    ws.compute_layout(80, 24)
        .into_iter()
        .map(|(n, r, f)| (n, r.width, f))
        .collect()
}

#[test]
fn single_pane_fills_the_viewport() {
    let ws = main_tab_ws();
    let layout = ws.compute_layout(100, 50);
    assert_eq!(layout.len(), 1);
    let (name, rect, focused) = &layout[0];
    assert_eq!(name, "pane1");
    assert_eq!(*rect, Rect::new(0, 0, 100, 50));
    assert!(focused);
}

#[test]
fn split_focuses_the_new_pane() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    let layout = ws.compute_layout(100, 50);
    let p1 = layout.iter().find(|(n, ..)| n == "pane1").unwrap();
    let p2 = layout.iter().find(|(n, ..)| n == "pane2").unwrap();
    assert_eq!(p1.1, Rect::new(0, 0, 50, 50));
    assert_eq!(p2.1, Rect::new(51, 0, 49, 50));
    assert!(p2.2);
}

#[test]
fn split_percent_gives_new_pane_that_share() {
    let mut ws = main_tab_ws();
    ws.split_pane(
        Some("pane1"),
        "pane2".to_string(),
        Direction::Horizontal,
        Some(25),
        false,
    )
    .unwrap();
    let w = widths(&ws);
    let p2 = w.iter().find(|(n, ..)| n == "pane2").unwrap();
    assert_eq!(p2.1, 20);
    assert!(!p2.2, "focus false keeps focus on pane1");
}

#[test]
fn default_splits_balance_each_axis_without_moving_custom_dividers() {
    for direction in [Direction::Horizontal, Direction::Vertical] {
        for (first, second, expected) in [
            (None, None, [30, 30, 30]),
            (Some(25), None, [68, 11, 11]),
            (None, Some(25), [46, 33, 11]),
        ] {
            let mut ws = main_tab_ws();
            ws.split_pane(Some("pane1"), "pane2".into(), direction, first, true)
                .unwrap();
            ws.split_pane(Some("pane2"), "pane3".into(), direction, second, true)
                .unwrap();
            let sizes: Vec<_> = ws
                .compute_layout(92, 92)
                .into_iter()
                .map(|(_, rect, _)| match direction {
                    Direction::Horizontal => rect.width,
                    Direction::Vertical => rect.height,
                })
                .collect();
            assert_eq!(sizes, expected, "{direction:?}: {first:?}, {second:?}");
        }
    }
}

#[test]
fn split_unknown_target_is_an_error() {
    let mut ws = main_tab_ws();
    assert!(
        ws.split_pane(
            Some("nope"),
            "x".to_string(),
            Direction::Vertical,
            None,
            true
        )
        .is_err()
    );
}

#[test]
fn new_window_without_focus_keeps_active_window() {
    let mut ws = main_tab_ws();
    ws.new_window_with_focus("second".into(), "s".into(), false);
    assert_eq!(ws.active_idx, 0);
    ws.new_window_with_focus("third".into(), "t".into(), true);
    assert_eq!(ws.active_idx, 2);
}

#[test]
fn window_cycling_and_last_window_toggle() {
    let mut ws = Workspace::new("main".into());
    ws.new_window("w0".into(), "a".into());
    ws.new_window("w1".into(), "b".into());
    assert_eq!(ws.active_idx, 1);

    assert!(ws.last_window_switch());
    assert_eq!(ws.active_idx, 0);
    assert!(ws.last_window_switch());
    assert_eq!(ws.active_idx, 1);

    ws.next_window();
    assert_eq!(ws.active_idx, 0);
    ws.prev_window();
    assert_eq!(ws.active_idx, 1);
}

#[test]
fn last_window_is_refused_without_history() {
    let mut ws = Workspace::new("main".into());
    ws.new_window("w0".into(), "a".into());
    assert!(!ws.last_window_switch());
}

#[test]
fn focus_last_returns_to_previous_pane() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    assert!(ws.focus_last());
    let focused: Vec<String> = widths(&ws)
        .into_iter()
        .filter(|w| w.2)
        .map(|w| w.0)
        .collect();
    assert_eq!(focused, vec!["pane1".to_string()]);
    assert!(ws.focus_last(), "toggles back");
}

#[test]
fn renamed_window_keeps_its_name_against_auto_naming() {
    let mut ws = Workspace::new("main".into());
    ws.new_window("label".into(), "a".into());
    ws.rename_window(0, "work".into());
    ws.set_auto_name(0, Some("claude".into()));
    assert_eq!(ws.window_tabs()[0].name, "work");
}

#[test]
fn auto_name_falls_back_to_the_label() {
    let mut ws = Workspace::new("main".into());
    ws.new_window("label".into(), "a".into());
    ws.set_auto_name(0, Some("zsh".into()));
    assert_eq!(ws.window_tabs()[0].name, "zsh");
    ws.set_auto_name(0, None);
    assert_eq!(ws.window_tabs()[0].name, "label");
}

#[test]
fn rename_out_of_range_is_refused() {
    let mut ws = Workspace::new("main".into());
    assert!(!ws.rename_window(3, "x".into()));
}

#[test]
fn swap_exchanges_panes_across_windows() {
    let mut ws = main_tab_ws();
    ws.new_window("other".into(), "c".into());
    assert!(ws.swap("pane1", "c"));
    assert_eq!(ws.window_of("c"), Some(0));
    assert_eq!(ws.window_of("pane1"), Some(1));
    assert!(!ws.swap("pane1", "missing"));
}

#[test]
fn mark_pane_toggles_and_clears_and_updates_tabs() {
    let mut ws = main_tab_ws();
    ws.new_window("other".into(), "c".into());

    // Initially no mark
    assert_eq!(ws.marked_pane(), None);
    assert!(!ws.window_tabs()[0].has_marked);
    assert!(!ws.window_tabs()[1].has_marked);

    // Mark pane1 in window 0
    assert!(ws.mark_pane("pane1"));
    assert_eq!(ws.marked_pane(), Some("pane1"));
    assert!(ws.window_tabs()[0].has_marked);
    assert_eq!(ws.window_tabs()[0].marked_pane.as_deref(), Some("pane1"));
    assert!(!ws.window_tabs()[1].has_marked);

    // Marking same pane unmarks it
    assert!(!ws.mark_pane("pane1"));
    assert_eq!(ws.marked_pane(), None);
    assert!(!ws.window_tabs()[0].has_marked);

    // Mark pane in window 1
    assert!(ws.mark_pane("c"));
    assert_eq!(ws.marked_pane(), Some("c"));
    assert!(!ws.window_tabs()[0].has_marked);
    assert!(ws.window_tabs()[1].has_marked);

    // Marking nonexistent pane fails
    assert!(!ws.mark_pane("nonexistent"));
    // Old mark is preserved
    assert_eq!(ws.marked_pane(), Some("c"));

    // Clear mark
    ws.clear_mark_pane();
    assert_eq!(ws.marked_pane(), None);
}

#[test]
fn marked_pane_lifecycle_swap_and_removal() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    ws.mark_pane("pane2");
    assert_eq!(ws.marked_pane(), Some("pane2"));

    // Swap panes: pane2 is still the marked pane
    assert!(ws.swap("pane1", "pane2"));
    assert_eq!(ws.marked_pane(), Some("pane2"));

    // Removing pane2 clears the mark
    ws.remove("pane2");
    assert_eq!(ws.marked_pane(), None);

    // Creating another window, marking its pane, and killing the window clears mark
    let win2 = ws.new_window("win2".into(), "leaf".into());
    ws.mark_pane("leaf");
    assert_eq!(ws.marked_pane(), Some("leaf"));
    ws.kill_window(win2);
    assert_eq!(ws.marked_pane(), None);
}

#[test]
fn break_pane_moves_it_into_its_own_window() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    assert!(ws.break_pane("pane2"));
    assert_eq!(ws.windows.len(), 2);
    assert_eq!(ws.active_idx, 1);
    assert_eq!(ws.window_of("pane2"), Some(1));
    assert_eq!(ws.window_of("pane1"), Some(0));
}

#[test]
fn break_refuses_a_lone_pane() {
    let mut ws = main_tab_ws();
    assert!(!ws.break_pane("pane1"));
}

#[test]
fn kill_window_returns_its_panes_and_clamps_active() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    ws.new_window("second".into(), "s".into());
    assert_eq!(ws.active_idx, 1);
    let panes = ws.kill_window(1).unwrap();
    assert_eq!(panes, vec!["s".to_string()]);
    assert_eq!(ws.windows.len(), 1);
    assert_eq!(ws.active_idx, 0);
    assert!(ws.kill_window(5).is_none());
}

#[test]
fn select_layout_cycles_when_no_preset_given() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    assert!(ws.select_layout(None));
    let first: Vec<u16> = widths(&ws).iter().map(|w| w.1).collect();
    assert_eq!(first.iter().sum::<u16>() + 1, 80, "even-horizontal");

    assert!(ws.select_layout(None));
    let vertical: Vec<u16> = widths(&ws).iter().map(|w| w.1).collect();
    assert!(
        vertical.iter().all(|w| *w == 80),
        "even-vertical stacks full width"
    );

    assert!(ws.select_layout(Some(LayoutPreset::MainVertical)));
    let main = widths(&ws);
    assert!((46..=48).contains(&main[0].1));
}

#[test]
fn resize_split_moves_the_border_and_reports_missing_borders() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    assert!(ws.resize_split("pane1", Side::Right, 10, 80, 24));
    let w = widths(&ws);
    assert_eq!(w[0].1, 50);
    assert!(ws.resize_split("pane2", Side::Left, 5, 80, 24));
    assert_eq!(widths(&ws)[0].1, 45);
    assert!(!ws.resize_split("pane1", Side::Up, 2, 80, 24));
    assert!(!ws.resize_split("ghost", Side::Right, 2, 80, 24));
}

#[test]
fn removing_a_pane_drops_empty_windows() {
    let mut ws = main_tab_ws();
    ws.new_window("second".into(), "s".into());
    ws.remove("s");
    assert_eq!(ws.windows.len(), 1);
    assert!(ws.active_idx < ws.windows.len());
}

#[test]
fn pane_count_spans_windows() {
    let mut ws = super::two_windows();
    ws.add_or_split("pane3".to_string(), Direction::Horizontal);
    assert_eq!(ws.pane_count(), 3);
}

/// Three panes side by side, `c` focused: slot order `a b c`.
fn three_ws() -> Workspace {
    super::tab_with(&["a", "b", "c"])
}

fn slot_names(ws: &Workspace) -> Vec<String> {
    ws.compute_layout(90, 10)
        .into_iter()
        .map(|(n, ..)| n)
        .collect()
}

fn focused(ws: &Workspace) -> Option<String> {
    ws.compute_layout(90, 10)
        .into_iter()
        .find(|(_, _, f)| *f)
        .map(|(n, ..)| n)
}

#[test]
fn rotate_moves_each_pane_one_slot_and_rotating_back_restores_the_order() {
    for (down, after_one) in [(false, ["b", "c", "a"]), (true, ["c", "a", "b"])] {
        let mut ws = three_ws();
        assert!(ws.rotate_active(down, false));
        assert_eq!(slot_names(&ws), after_one);
        assert_eq!(focused(&ws).as_deref(), Some("c"), "focus follows the pane");
        assert!(ws.rotate_active(!down, false));
        assert_eq!(slot_names(&ws), ["a", "b", "c"]);
        assert_eq!(focused(&ws).as_deref(), Some("c"));
    }
}

#[test]
fn rotate_keeps_the_geometry_and_only_moves_names() {
    let mut ws = three_ws();
    let before: Vec<Rect> = ws
        .compute_layout(90, 10)
        .into_iter()
        .map(|(_, r, _)| r)
        .collect();
    assert!(ws.rotate_active(false, false));
    let after: Vec<Rect> = ws
        .compute_layout(90, 10)
        .into_iter()
        .map(|(_, r, _)| r)
        .collect();
    assert_eq!(before, after);
}

#[test]
fn rotate_with_one_pane_is_a_no_op_and_without_a_window_is_refused() {
    let mut ws = Workspace::new("main".to_string());
    assert!(!ws.rotate_active(false, false));
    ws.add_or_split("solo".to_string(), Direction::Horizontal);
    assert!(ws.rotate_active(true, false));
    assert_eq!(slot_names(&ws), ["solo"]);
}

#[test]
fn rotate_keeps_the_zoom_only_when_asked() {
    let mut ws = three_ws();
    assert!(ws.set_zoom(Some(true)));
    assert!(ws.rotate_active(true, true));
    assert!(ws.window_tabs()[0].zoomed);
    assert!(ws.rotate_active(true, false));
    assert!(!ws.window_tabs()[0].zoomed);
}

/// The focused pane after `b` joins `a`'s window, with or without `-d`.
fn focus_after_join(detach: bool) -> Option<String> {
    let mut ws = Workspace::new("main".to_string());
    ws.new_window("w1".to_string(), "a".to_string());
    ws.new_window("w2".to_string(), "b".to_string());
    assert!(ws.select_window(0));
    ws.join_pane("b", "a", Direction::Horizontal, detach)
        .unwrap();
    assert_eq!(ws.window_of("b"), Some(0));
    ws.active_window().unwrap().focused.clone()
}

#[test]
fn join_pane_keeps_the_active_pane_with_detach_and_focuses_the_joined_pane_without() {
    assert_eq!(focus_after_join(true).as_deref(), Some("a"));
    assert_eq!(focus_after_join(false).as_deref(), Some("b"));
}

#[test]
fn join_pane_with_detach_keeps_the_active_window_when_the_focused_pane_moves() {
    let mut ws = Workspace::new("main".to_string());
    ws.add_or_split("a".to_string(), Direction::Horizontal);
    ws.split_pane(
        Some("a"),
        "c".to_string(),
        Direction::Horizontal,
        None,
        false,
    )
    .unwrap();
    ws.new_window("w1".to_string(), "b".to_string());
    assert!(ws.select_window(0));
    ws.join_pane("a", "b", Direction::Horizontal, true).unwrap();
    assert_eq!(ws.window_of("a"), Some(1));
    assert_eq!(ws.active_window().unwrap().focused.as_deref(), Some("c"));
}

#[test]
fn zoomed_at_and_zoom_window_of_follow_the_window_holding_the_pane() {
    let mut ws = Workspace::new("main".to_string());
    ws.new_window("w1".to_string(), "a".to_string());
    ws.new_window("w2".to_string(), "b".to_string());
    ws.zoom_window_of("a");
    assert!(ws.zoomed_at(Some("a")));
    assert!(!ws.zoomed_at(Some("b")));
    assert!(!ws.zoomed_at(None));
}

#[test]
fn mirrored_main_vertical_puts_the_main_pane_on_the_right() {
    let mut ws = three_ws();
    assert!(ws.select_layout(Some(LayoutPreset::MainVerticalMirrored)));
    let layout = ws.compute_layout(100, 50);
    let main = layout.iter().find(|(n, ..)| n == "a").unwrap().1;
    assert_eq!(main.height, 50);
    for (name, rect, _) in layout.iter().filter(|(n, ..)| n != "a") {
        assert!(
            rect.x + rect.width <= main.x,
            "{name} is left of the main pane"
        );
    }
}

#[test]
fn mirrored_main_horizontal_puts_the_main_pane_at_the_bottom() {
    let mut ws = three_ws();
    assert!(ws.select_layout(Some(LayoutPreset::MainHorizontalMirrored)));
    let layout = ws.compute_layout(100, 50);
    let main = layout.iter().find(|(n, ..)| n == "a").unwrap().1;
    assert_eq!(main.width, 100);
    for (name, rect, _) in layout.iter().filter(|(n, ..)| n != "a") {
        assert!(
            rect.y + rect.height <= main.y,
            "{name} is above the main pane"
        );
    }
}

#[test]
fn next_layout_cycles_through_every_preset_including_the_mirrored_ones() {
    let mut ws = three_ws();
    let mut seen = Vec::new();
    for _ in LayoutPreset::ALL {
        assert!(ws.select_layout(None));
        seen.push(ws.active_window().and_then(|w| w.preset).unwrap());
    }
    assert_eq!(seen, LayoutPreset::ALL);
}

#[test]
fn every_preset_name_parses_back_to_itself() {
    for preset in LayoutPreset::ALL {
        assert_eq!(LayoutPreset::parse(preset.name()), Some(preset));
    }
    assert_eq!(
        LayoutPreset::parse("main-vertical-mirrored"),
        Some(LayoutPreset::MainVerticalMirrored)
    );
    assert_eq!(
        LayoutPreset::parse("main-horizontal-mirrored"),
        Some(LayoutPreset::MainHorizontalMirrored)
    );
    assert_eq!(LayoutPreset::parse("main-mirrored"), None);
}

/// Two panes in window 0 (`b` focused, `a` beside it), then a second window `w`.
fn zoomable() -> Workspace {
    let mut ws = Workspace::new("main".to_string());
    ws.add_or_split("a".to_string(), Direction::Horizontal);
    ws.split_pane(
        Some("a"),
        "b".to_string(),
        Direction::Horizontal,
        None,
        true,
    )
    .unwrap();
    ws.new_window("w".to_string(), "c".to_string());
    ws.select_window(0);
    ws
}

#[test]
fn zooming_a_background_window_keeps_the_active_tab_and_rejects_stale_focus() {
    let mut ws = zoomable();
    ws.focus("a");
    assert!(ws.zoom_focused("c", None));
    assert!(ws.zoomed_at(Some("c")));
    assert_eq!(ws.active_window().unwrap().focused.as_deref(), Some("a"));
    assert!(!ws.zoom_focused("b", Some(true)));
    assert!(!ws.zoom_focused("removed", None));
    assert!(!ws.zoomed_at(None));
    assert!(ws.zoom_focused("c", Some(false)));
    assert!(!ws.zoomed_at(Some("c")));
}

#[test]
fn zoom_applies_to_the_active_window_and_toggles() {
    let mut ws = zoomable();
    assert!(!ws.window_tabs()[0].zoomed);
    assert!(ws.set_zoom(None));
    assert!(ws.window_tabs()[0].zoomed);
    assert!(ws.set_zoom(Some(true)));
    assert!(ws.window_tabs()[0].zoomed, "on stays on");
    assert!(ws.set_zoom(None));
    assert!(!ws.window_tabs()[0].zoomed);
}

#[test]
fn zoom_is_cleared_by_split_removal_layout_and_window_switches() {
    let mut ws = zoomable();
    ws.set_zoom(Some(true));
    ws.select_layout(Some(LayoutPreset::Tiled));
    assert!(!ws.window_tabs()[0].zoomed, "a layout change unzooms");

    ws.set_zoom(Some(true));
    ws.split_pane(Some("b"), "d".to_string(), Direction::Vertical, None, false)
        .unwrap();
    assert!(!ws.window_tabs()[0].zoomed, "a split unzooms");

    ws.set_zoom(Some(true));
    ws.remove("d");
    assert!(
        !ws.window_tabs()[0].zoomed,
        "losing a pane of the window unzooms it"
    );

    ws.set_zoom(Some(true));
    ws.next_window();
    assert!(
        !ws.window_tabs()[0].zoomed,
        "the window left behind unzooms"
    );
}

#[test]
fn focus_unzooms_unless_kept_and_keeps_the_window_active() {
    let mut ws = zoomable();
    ws.set_zoom(Some(true));
    assert!(ws.focus_with("b", true));
    assert!(ws.window_tabs()[0].zoomed);
    assert!(ws.focus_last_with(true));
    assert!(ws.window_tabs()[0].zoomed);
    assert!(ws.focus("a"));
    assert!(!ws.window_tabs()[0].zoomed);
    assert!(!ws.focus("nosuch"));
}

#[test]
fn window_tabs_report_the_active_pane_of_each_window() {
    let mut ws = zoomable();
    ws.focus("b");
    let tabs = ws.window_tabs();
    assert_eq!(tabs[0].focused.as_deref(), Some("b"));
    assert_eq!(tabs[1].focused.as_deref(), Some("c"));
}

#[test]
fn window_tabs_without_zoom_fields_deserialize_as_unzoomed() {
    let tab: mpx::layout::WindowTab =
        serde_json::from_str(r#"{"index":0,"name":"a","is_active":true}"#).unwrap();
    assert!(!tab.zoomed);
    assert_eq!(tab.focused, None);
}

#[test]
fn input_off_is_per_pane_and_forgotten_with_the_pane() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    ws.set_input_off("pane1", true);
    assert!(ws.input_off("pane1"));
    assert!(!ws.input_off("pane2"));
    ws.set_input_off("pane1", false);
    assert!(!ws.input_off("pane1"));
    ws.set_input_off("pane2", true);
    ws.remove("pane2");
    assert!(!ws.input_off("pane2"));
}

#[test]
fn closing_the_focused_pane_focuses_the_most_recently_focused_one() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    ws.add_or_split("pane3".to_string(), Direction::Horizontal);
    ws.focus("pane1");
    ws.remove("pane1");
    assert_eq!(focused(&ws).as_deref(), Some("pane3"));
    ws.remove("pane3");
    assert_eq!(focused(&ws).as_deref(), Some("pane2"));
}

#[test]
fn closing_an_unfocused_pane_keeps_focus_and_forgets_it_for_later() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    ws.add_or_split("pane3".to_string(), Direction::Horizontal);
    ws.remove("pane2");
    assert_eq!(focused(&ws).as_deref(), Some("pane3"));
    ws.remove("pane3");
    assert_eq!(focused(&ws).as_deref(), Some("pane1"));
}

#[test]
fn closing_without_history_focuses_the_pane_before_it_then_the_one_after() {
    let mut win = mpx::layout::Window::new(0, "w".to_string(), "a".to_string());
    for name in ["b", "c"] {
        win.split_at(
            Some("a"),
            name.to_string(),
            Direction::Horizontal,
            None,
            false,
        );
    }
    assert_eq!(win.leaves(), ["a", "c", "b"]);
    win.focused = Some("c".to_string());
    win.remove("c");
    assert_eq!(win.focused.as_deref(), Some("a"));
    win.remove("a");
    assert_eq!(win.focused.as_deref(), Some("b"));
}

#[test]
fn focus_last_alternates_between_the_two_most_recent_panes() {
    let mut ws = main_tab_ws();
    ws.add_or_split("pane2".to_string(), Direction::Horizontal);
    ws.add_or_split("pane3".to_string(), Direction::Horizontal);
    assert!(ws.focus_last());
    assert_eq!(focused(&ws).as_deref(), Some("pane2"));
    assert!(ws.focus_last());
    assert_eq!(focused(&ws).as_deref(), Some("pane3"));
}

#[test]
fn filling_sparse_window_numbers_preserves_the_selected_window() {
    let mut ws = main_tab_ws();
    ws.set_renumber_windows(false);
    let id = ws.window_id_at(0).unwrap();
    for n in [1, 2, 4, 6, 9, 10, 11, 14, 18, 19] {
        assert_eq!(ws.link_restored(id, n), n);
    }
    for n in [3, 5, 7, 8, 12, 13, 15, 16, 17, 20] {
        let key = format!("fresh{n}");
        assert_eq!(ws.new_window_with_focus(key.clone(), key, false), n);
        let selected = ws.window_tabs().into_iter().find(|t| t.is_active).unwrap();
        assert_eq!(selected.index, 0);
        assert_eq!(ws.focused_at(0).as_deref(), Some("pane1"));
    }
}

#[test]
fn pane_listings_follow_links_across_removal_and_reordering() {
    let mut ws = main_tab_ws();
    ws.set_renumber_windows(false);
    let removed = ws.new_window("drop".into(), "gone".into());
    let keep = ws.new_window("keep".into(), "left".into());
    ws.split_pane(None, "right".into(), Direction::Horizontal, None, true)
        .unwrap();
    ws.kill_window(removed).unwrap();
    let alias = ws.link_restored(ws.window_id_at(keep).unwrap(), 14);
    let other = ws.new_window("new".into(), "extra".into());
    assert_eq!(other, removed);
    assert!(ws.select_window(alias));
    assert!(ws.rename_window(keep, "shared".into()));
    let numbers = ws.pane_numbers();
    assert_eq!(numbers.len(), 4);
    assert_eq!(numbers["left"], alias);
    assert_eq!(numbers["right"], alias);
    assert_eq!(numbers["extra"], other);
    let active = ws.window_tabs().into_iter().find(|w| w.is_active).unwrap();
    assert_eq!(active.name, "shared");
    assert_eq!(active.linked, [keep, alias]);
    assert!(ws.select_window(0));
    assert_eq!(ws.pane_numbers()["right"], keep);
    ws.swap_windows(other, keep).unwrap();
    let moved = ws.pane_numbers();
    assert_eq!(moved["left"], other);
    assert_eq!(moved["extra"], keep);
    assert_eq!(ws.focused_at(keep).as_deref(), Some("extra"));
    for (name, number) in moved {
        assert_eq!(ws.number_of(name), Some(number));
    }
}

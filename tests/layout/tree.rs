use mpx::layout::tree::{Direction, preset_tree};
use mpx::layout::{LayoutNode, Rect};
use mpx::protocol::{LayoutPreset, Side};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn rects_of(node: &LayoutNode, bounds: Rect) -> Vec<(String, Rect)> {
    node.compute_rects(bounds)
}

fn rect_of(rects: &[(String, Rect)], name: &str) -> Rect {
    let (_, rect) = rects.iter().find(|(n, _)| n == name).unwrap();
    *rect
}

fn width_of(rects: &[(String, Rect)], name: &str) -> u16 {
    rect_of(rects, name).width
}

fn height_of(rects: &[(String, Rect)], name: &str) -> u16 {
    rect_of(rects, name).height
}

const VIEW: Rect = Rect {
    x: 0,
    y: 0,
    width: 80,
    height: 24,
};

#[test]
fn even_horizontal_splits_width_evenly() {
    let tree = preset_tree(LayoutPreset::EvenHorizontal, &names(&["a", "b", "c"])).unwrap();
    let rects = rects_of(&tree, VIEW);
    for name in ["a", "b", "c"] {
        assert!((25..=27).contains(&width_of(&rects, name)), "{name} width");
        assert_eq!(height_of(&rects, name), 24);
    }
}

#[test]
fn even_vertical_splits_height_evenly() {
    let tree = preset_tree(LayoutPreset::EvenVertical, &names(&["a", "b"])).unwrap();
    let rects = rects_of(&tree, VIEW);
    assert_eq!(width_of(&rects, "a"), 80);
    assert_eq!(height_of(&rects, "a") + height_of(&rects, "b") + 1, 24);
    assert!((11..=12).contains(&height_of(&rects, "a")));
}

#[test]
fn main_vertical_gives_first_pane_sixty_percent_width() {
    let tree = preset_tree(LayoutPreset::MainVertical, &names(&["main", "x", "y"])).unwrap();
    let rects = rects_of(&tree, VIEW);
    assert!((46..=48).contains(&width_of(&rects, "main")));
    assert_eq!(height_of(&rects, "x") + height_of(&rects, "y") + 1, 24);
}

#[test]
fn main_horizontal_gives_first_pane_sixty_percent_height() {
    let tree = preset_tree(LayoutPreset::MainHorizontal, &names(&["main", "x", "y"])).unwrap();
    let rects = rects_of(&tree, VIEW);
    assert!((13..=15).contains(&height_of(&rects, "main")));
    assert_eq!(width_of(&rects, "main"), 80);
}

#[test]
fn tiled_arranges_a_grid() {
    let tree = preset_tree(LayoutPreset::Tiled, &names(&["a", "b", "c", "d"])).unwrap();
    let rects = rects_of(&tree, VIEW);
    assert_eq!(rects.len(), 4);
    let mut origins: Vec<(u16, u16)> = rects.iter().map(|(_, r)| (r.x, r.y)).collect();
    origins.sort();
    origins.dedup();
    assert_eq!(origins.len(), 4, "four distinct cells");
    assert!((39..=40).contains(&width_of(&rects, "a")));
}

#[test]
fn preset_needs_panes() {
    assert!(preset_tree(LayoutPreset::Tiled, &[]).is_none());
}

#[test]
fn split_with_ratio_gives_new_pane_its_share() {
    let mut node = LayoutNode::leaf("a".to_string());
    assert!(node.split_leaf_with("a", "b".to_string(), Direction::Horizontal, 0.75));
    let rects = rects_of(&node, VIEW);
    assert_eq!(width_of(&rects, "a"), 59);
    assert_eq!(width_of(&rects, "b"), 20);
}

#[test]
fn split_unknown_target_changes_nothing() {
    let original = LayoutNode::leaf("a".into());
    let mut tree = original.clone();
    assert!(!tree.split_leaf("zzz", "b".into(), Direction::Vertical));
    assert_eq!(tree, original);
}

#[test]
fn resize_moves_the_nearest_border_towards_the_side() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf("a", "b".to_string(), Direction::Horizontal);
    assert!(node.resize_border("a", Side::Right, 10, VIEW));
    assert_eq!(width_of(&rects_of(&node, VIEW), "a"), 50);

    assert!(node.resize_border("b", Side::Left, 15, VIEW));
    assert_eq!(width_of(&rects_of(&node, VIEW), "a"), 35);
}

#[test]
fn resize_clamps_the_ratio() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf("a", "b".to_string(), Direction::Horizontal);
    assert!(node.resize_border("a", Side::Right, 500, VIEW));
    let a = width_of(&rects_of(&node, VIEW), "a");
    assert!((70..=71).contains(&a), "ratio clamped to 0.9, got {a}");
}

#[test]
fn resize_without_matching_border_is_refused() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf("a", "b".to_string(), Direction::Horizontal);
    assert!(!node.resize_border("a", Side::Down, 3, VIEW));
    assert!(
        !node.resize_border("a", Side::Left, 3, VIEW),
        "a is leftmost"
    );
}

#[test]
fn map_leaves_rewrites_names() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf("a", "b".to_string(), Direction::Vertical);
    node.map_leaves(&mut |n: &mut String| n.push('!'));
    assert_eq!(node.all_leaves(), vec!["a!".to_string(), "b!".to_string()]);
    assert!(node.has_leaf("b!"));
    assert!(!node.has_leaf("b"));
}

#[test]
fn spreading_evens_out_panes_and_keeps_their_arrangement() {
    // a | (b | (c / d)): three columns, the last one stacked.
    let mut tree = LayoutNode::leaf("a".into());
    tree.split_leaf_with("a", "b".into(), Direction::Horizontal, 0.5);
    tree.split_leaf_with("b", "c".into(), Direction::Horizontal, 0.5);
    tree.split_leaf_with("c", "d".into(), Direction::Vertical, 0.8);
    tree.spread();
    let rects = rects_of(&tree, VIEW);
    for name in ["a", "b", "c"] {
        assert!((25..=27).contains(&width_of(&rects, name)), "{name} width");
    }
    assert_eq!(
        width_of(&rects, "c"),
        width_of(&rects, "d"),
        "c and d stay stacked"
    );
    assert!(height_of(&rects, "c").abs_diff(height_of(&rects, "d")) <= 1);
}

#[test]
fn leaf_count_and_position_follow_layout_order() {
    let mut node = LayoutNode::leaf("a".to_string());
    assert!(node.split_leaf("a", "b".to_string(), Direction::Vertical));
    assert!(node.split_leaf("b", "c".to_string(), Direction::Horizontal));
    assert!(node.split_leaf("a", "d".to_string(), Direction::Horizontal));
    let order = node.all_leaves();
    assert_eq!(node.leaf_count(), order.len());
    for (at, name) in order.iter().enumerate() {
        assert_eq!(node.leaf_position(name), Some(at));
    }
    assert_eq!(node.leaf_position("zzz"), None);
}

#[test]
fn removing_a_leaf_gives_its_sibling_the_whole_split() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf("a", "b".to_string(), Direction::Horizontal);
    assert_eq!(
        node.remove_leaf("a"),
        Some(LayoutNode::leaf("b".to_string()))
    );
}

#[test]
fn removing_the_only_leaf_leaves_no_tree() {
    assert_eq!(LayoutNode::leaf("a".to_string()).remove_leaf("a"), None);
}

#[test]
fn removing_an_absent_leaf_keeps_the_tree() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf("a", "b".to_string(), Direction::Vertical);
    assert_eq!(node.clone().remove_leaf("zzz"), Some(node));
}

#[test]
fn removing_from_a_nested_split_keeps_the_ratio_of_the_splits_left() {
    let mut node = LayoutNode::leaf("a".to_string());
    node.split_leaf_with("a", "b".to_string(), Direction::Horizontal, 0.25);
    node.split_leaf_with("b", "c".to_string(), Direction::Vertical, 0.7);
    assert_eq!(
        node.remove_leaf("b"),
        Some(LayoutNode::Split {
            direction: Direction::Horizontal,
            ratio: 0.25,
            left: Box::new(LayoutNode::leaf("a".to_string())),
            right: Box::new(LayoutNode::leaf("c".to_string())),
        })
    );
}

#[test]
fn filtering_nested_panes_preserves_surviving_ratios_and_layout_order() {
    let mut tree = LayoutNode::leaf("header".into());
    assert!(tree.split_leaf_with("header", "right".into(), Direction::Vertical, 0.35));
    let before = tree.clone();
    assert!(tree.split_leaf("header", "left".into(), Direction::Horizontal));
    assert!(tree.split_leaf("right", "tail".into(), Direction::Horizontal));
    assert!(tree.split_leaf("left", "temp".into(), Direction::Vertical));
    assert_eq!(
        tree.leaves().collect::<Vec<_>>(),
        ["header", "left", "temp", "right", "tail"]
    );
    let restored = tree
        .retain_leaves(&mut |name| matches!(name, "header" | "right"))
        .unwrap();
    assert_eq!(restored, before);
    assert!(restored.retain_leaves(&mut |_| false).is_none());
}

pub mod geometry;
pub(crate) mod insertion;
pub mod tree;
pub mod workspace;

pub use geometry::Rect;
pub use tree::{Direction, Divider, LayoutNode};
pub use workspace::{
    Link, LinkPlace, RestoredLayout, Window, WindowTab, Workspace, window_not_found,
};

pub fn find_pane_rect(panes: &[(String, Rect, bool)], name: &str) -> Option<Rect> {
    panes
        .iter()
        .find_map(|(pane, rect, _)| (pane == name).then_some(*rect))
}

/// The item after (`next`) or before the one at `idx`, wrapping around; none without another.
pub fn neighbor<T>(items: &[T], idx: usize, next: bool) -> Option<&T> {
    (items.len() > 1).then(|| &items[wrap_step(idx, items.len(), next)])
}

/// The index after (`next`) or before `idx` in a list of `len` items, wrapping around.
pub fn wrap_step(idx: usize, len: usize, next: bool) -> usize {
    if next {
        (idx + 1) % len
    } else {
        (idx + len - 1) % len
    }
}

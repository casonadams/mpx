use super::{Link, Window, WindowTab, Workspace};
use std::collections::HashMap;

impl Workspace {
    pub(crate) fn linked_at(&self, pos: usize) -> Option<(&Link, &Window)> {
        Some((self.links.get(pos)?, self.window_at(pos)?))
    }

    /// Every index with the window it shows, in number order.
    pub fn linked(&self) -> impl Iterator<Item = (&Link, &Window)> + '_ {
        self.links
            .iter()
            .filter_map(|link| Some((link, self.window_by_id(link.window)?)))
    }

    /// Resolve every pane for a listing in one walk of the layouts.
    /// Prefer the active link, then the lowest index, as in `number_of`.
    pub fn pane_numbers(&self) -> HashMap<&str, usize> {
        let mut numbers = vec![None; self.windows.len()];
        for (pos, link) in self.links.iter().enumerate() {
            if let Some(slot) = self.window_position(link.window)
                && (numbers[slot].is_none() || pos == self.active_idx)
            {
                numbers[slot] = Some(link.number);
            }
        }
        let mut panes = HashMap::with_capacity(self.windows.len());
        for (window, number) in self.windows.iter().zip(numbers) {
            if let (Some(root), Some(number)) = (&window.root, number) {
                for name in root.leaves() {
                    panes.insert(name, number);
                }
            }
        }
        panes
    }

    pub fn window_tabs(&self) -> Vec<WindowTab> {
        // Most windows have just one index. Only group links if there
        // are aliases, and keep the original number order.
        let mut grouped = HashMap::<usize, Vec<usize>>::new();
        if self.links.len() > self.windows.len() {
            for link in &self.links {
                grouped.entry(link.window).or_default().push(link.number);
            }
        }
        self.links
            .iter()
            .enumerate()
            .filter_map(|(i, link)| {
                let w = self.window_by_id(link.window)?;
                let marked_pane = self.marked_pane.as_ref().filter(|m| w.contains(m)).cloned();
                Some(WindowTab {
                    index: link.number,
                    name: w.name.clone(),
                    is_active: i == self.active_idx,
                    is_last: Some(i) == self.last_window,
                    has_activity: link.has_activity,
                    has_bell: link.has_bell,
                    has_silence: link.has_silence,
                    synchronized: w.synchronized,
                    zoomed: w.zoomed,
                    focused: w.focused.clone(),
                    recent: w.recent_panes(),
                    has_marked: marked_pane.is_some(),
                    marked_pane,
                    agent_badge: None,
                    linked: grouped
                        .get(&link.window)
                        .cloned()
                        .unwrap_or_else(|| vec![link.number]),
                })
            })
            .collect()
    }
}

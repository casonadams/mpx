//! Split dividers arrive in postorder, with the first pane on either side
//! as a stable resize target. Count columns and rows independently so a
//! stack of panes still occupies one column alongside its neighbour.
use mpx::rex::workspace::{Board, Divider, Edit};
use std::collections::HashMap;

struct Split<'a> {
    divider: &'a Divider,
    ratio: f32,
    before: &'a [mpx::rex::workspace::Pane],
    after: &'a [mpx::rex::workspace::Pane],
}

fn splits(board: &Board) -> Vec<Split<'_>> {
    let mut groups: HashMap<_, _> = board
        .panes
        .iter()
        .enumerate()
        .map(|(i, p)| (p.item.id.as_str(), (i..i + 1, [1usize, 1usize])))
        .collect();
    let mut result = Vec::new();
    for d in &board.dividers {
        let Some((left, a)) = groups.remove(d.before.as_str()) else {
            continue;
        };
        let Some((right, b)) = groups.remove(d.after.as_str()) else {
            continue;
        };
        let axis = usize::from(!d.horizontal);
        let mut span = [a[0].max(b[0]), a[1].max(b[1])];
        span[axis] = a[axis] + b[axis];
        groups.insert(d.before.as_str(), (left.start..right.end, span));
        result.push(Split {
            divider: d,
            ratio: a[axis] as f32 / span[axis] as f32,
            before: &board.panes[left],
            after: &board.panes[right],
        });
    }
    result
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.0001
}

/// A zoomed board omits the hidden panes. Keep the full layout until it
/// returns, and remember which dividers are still waiting for a resize.
#[derive(Default)]
pub struct History {
    before_zoom: Option<Box<Board>>,
    requested: HashMap<String, f32>,
}

impl History {
    pub fn update<'a>(&mut self, previous: &Board, next: &'a Board) -> Vec<Edit<'a>> {
        if previous.identity != next.identity
            || previous.client != next.client
            || previous.active != next.active
        {
            *self = Self::default();
            return Vec::new();
        }
        if next.zoomed {
            if !previous.zoomed {
                self.before_zoom = Some(Box::new(previous.clone()));
            }
            return Vec::new();
        }
        let full = self.before_zoom.take();
        let previous = full.as_deref().unwrap_or(previous);
        if previous.zoomed {
            return Vec::new();
        }
        if previous.panes.len() == next.panes.len() {
            // A size change either acknowledged our edit or replaced it
            // with a user's drag. In either case the new ratio wins.
            self.requested.retain(|id, _| {
                let ratio = |b: &Board| b.dividers.iter().find(|d| d.id == *id).map(|d| d.ratio);
                ratio(previous).is_some() && ratio(previous) == ratio(next)
            });
            return Vec::new();
        }
        if next.server_balances_splits && previous.panes.len() < next.panes.len() {
            self.requested.clear();
            return Vec::new();
        }
        self.redistribute(previous, next)
    }

    fn redistribute<'a>(&mut self, previous: &Board, next: &'a Board) -> Vec<Edit<'a>> {
        let old = splits(previous);
        let pending = std::mem::take(&mut self.requested);
        let mut edits = Vec::new();
        for split in splits(next) {
            let d = split.divider;
            // Closing a leading pane can give a surviving split a new id.
            let prior = old.iter().find(|prior| {
                prior.divider.horizontal == d.horizontal
                    && (prior.divider.id == d.id
                        || (prior.before.iter().any(|p| p.item.id == d.before)
                            && prior.after.iter().any(|p| p.item.id == d.after)))
            });
            let current = if let Some(prior) = prior {
                // A second split can arrive before the first resize has
                // been reflected in the view. Supersede that request,
                // while leaving custom ratios from any device alone.
                let sent = pending.get(&prior.divider.id).copied();
                let unchanged = same(d.ratio, prior.divider.ratio);
                let acknowledged = sent.is_some_and(|ratio| same(d.ratio, ratio));
                if !unchanged && !acknowledged {
                    continue;
                }
                let expected = sent.unwrap_or(d.ratio);
                if !same(expected, prior.ratio) {
                    continue;
                }
                expected
            } else {
                if !same(d.ratio, 0.5)
                    || previous.panes.len() >= next.panes.len()
                    || !previous
                        .panes
                        .iter()
                        .any(|p| p.item.id == d.before || p.item.id == d.after)
                {
                    continue;
                }
                d.ratio
            };
            if !same(split.ratio, current) {
                edits.push(Edit::Resize(d, split.ratio));
            }
            if !same(split.ratio, d.ratio) {
                self.requested.insert(d.id.clone(), split.ratio);
            }
        }
        edits
    }
}

/// An explicit balance also resets dragged dividers, in the focused layer.
pub fn manual(board: &Board) -> Vec<Edit<'_>> {
    let layer = board.focused().and_then(|p| p.layer);
    splits(board)
        .into_iter()
        .filter(|s| s.divider.layer == layer && !same(s.ratio, s.divider.ratio))
        .map(|s| Edit::Resize(s.divider, s.ratio))
        .collect()
}

//! Keep the live scrollback-free fast path. When a snapshot or resize
//! requires a replay, respect the height at which each run was drawn.
//! Replaying all cursor addresses at the newest height folds the bottom
//! of a taller screen into its last visible row and loses history.
use super::{PaneActor, Replay, VtScreen};

const MAX_CHANGES: usize = 64;

impl PaneActor {
    pub(super) fn record_height(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let at = self.ring.total_written();
        let oldest = self.ring.oldest_offset();
        let stale = self.heights.partition_point(|&(end, _)| end <= oldest);
        self.heights.drain(..stale);
        if at == oldest || self.heights.last().is_some_and(|&(end, _)| end == at) {
            return;
        }
        // Dragging a divider cannot grow the replay work without bound.
        if self.heights.len() == MAX_CHANGES {
            self.heights.remove(0);
        }
        self.heights.push((at, from));
    }

    /// Width reflows text. A change in height moves complete rows between
    /// the display and scrollback. Byte offsets refer to the retained tail,
    /// which may start after the earliest recorded resize.
    pub(super) fn rebuild(
        &self,
        log: &[u8],
        (cols, rows): (usize, usize),
        history: usize,
    ) -> VtScreen {
        let end = self.ring.total_written();
        let start = end - log.len() as u64;
        let first = self.heights.partition_point(|&(at, _)| at <= start);
        let changes = &self.heights[first..];
        let height = changes.first().map_or(rows, |&(_, h)| h);
        let mut screen = VtScreen::new(cols, height);
        // Even a live screen may have to pull rows back on a grow.
        let retained = changes.iter().fold(rows, |max, &(_, h)| max.max(h));
        screen.grid_mut().set_history_limit(history.max(retained));
        let mut offset = 0;
        for (at, height) in changes.iter().copied().chain([(end, rows)]) {
            let next = (at - start) as usize;
            screen.grid_mut().resize(cols, height);
            screen.feed(&log[offset..next]);
            offset = next;
        }
        screen.grid_mut().set_history_limit(history);
        screen
    }

    /// Feed only new bytes into an existing replay. A gap in the raw
    /// ring invalidates it just as a resize does.
    pub(super) fn replay(&mut self) -> (&VtScreen, &VtScreen) {
        let oldest = self.ring.oldest_offset();
        let replay = if self.replay.as_ref().is_none_or(|r| r.fed < oldest) {
            let grid = self.screen.grid();
            let (log, fed) = self.ring.since(oldest);
            let screen = self.rebuild(&log, (grid.cols, grid.rows), self.scrollback);
            self.replay.insert(Box::new(Replay { screen, fed }))
        } else {
            let replay = self.replay.as_mut().unwrap();
            let (bytes, next) = self.ring.since(replay.fed);
            replay.screen.feed(&bytes);
            replay.fed = next;
            replay
        };
        replay.screen.take_responses();
        replay.screen.take_passthroughs();
        replay.screen.take_alerts();
        (&replay.screen, &self.screen)
    }
}

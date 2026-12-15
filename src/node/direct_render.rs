use std::io;
use std::sync::{Arc, LazyLock};

use tokio::time::Instant;

use super::render_terminal::{RenderTerminal, State, Turn};
use crate::layout::Rect;
use crate::tui::app::FramePacing;
use crate::tui::canvas::Canvas;
use crate::tui::outer::SYNC_HOLD;
use crate::tui::render::{Compositor, PaneColors, RenderPaneContext, RowBatch};
use crate::vt::VtScreen;

// Direct rendering uses neutral colors. Keep the full palette out of
// each pane's suspended paint future, including panes with no renderer.
static COLORS: LazyLock<PaneColors> = LazyLock::new(PaneColors::default);

const HEAVY_CELLS: usize = 1440;
const ROWS_PER_TURN: usize = 4;

pub struct DirectRender {
    terminal: Arc<RenderTerminal>,
    rect: Rect,
    focused: bool,
    canvas: Canvas,
    frame: Vec<u8>,
    sent: usize,
    turn: Option<Turn>,
    waiting: bool,
    prepared: bool,
    pacing: FramePacing,
    hold: Option<Instant>,
}

impl DirectRender {
    pub(crate) fn new(terminal: Arc<RenderTerminal>, rect: Rect, focused: bool) -> Self {
        Self {
            terminal,
            rect,
            focused,
            canvas: Canvas::default(),
            frame: Vec::new(),
            sent: 0,
            turn: None,
            waiting: false,
            prepared: false,
            pacing: FramePacing::default(),
            hold: None,
        }
    }

    pub(super) fn fits(&self, screen: &VtScreen) -> bool {
        let grid = screen.grid();
        (grid.cols, grid.rows) == (self.rect.width.into(), self.rect.height.into())
    }

    pub(super) fn revoke(&self) {
        self.terminal.revoke();
    }

    pub(super) fn key_pressed(&mut self) {
        self.pacing.key_pressed(Instant::now().into_std());
    }

    pub(super) fn change(&mut self, screen: &mut VtScreen) -> io::Result<()> {
        if !self.fits(screen) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // A fast PTY reader can drain the queue between every pair of
        // writes. Pace actual paints, just like the client renderers do.
        let now = Instant::now();
        self.pacing.pane_output(now.into_std(), self.focused);
        if screen.sync_output() {
            self.hold.get_or_insert(now + SYNC_HOLD);
        } else if self.hold.take().is_some() {
            self.pacing.frame_due = Some(now.into_std());
        }
        self.flush(screen)
    }

    pub(super) fn wake_at(&self) -> Option<Instant> {
        if self.waiting
            || self.prepared
            || self.sent != self.frame.len()
            || !self.terminal.running()
        {
            return None;
        }
        self.deadline()
    }

    fn deadline(&self) -> Option<Instant> {
        let due = Instant::from_std(self.pacing.frame_due?);
        Some(self.hold.map_or(due, |hold| hold.max(due)))
    }

    fn paint_due(&self) -> bool {
        !self.prepared
            && self.sent == self.frame.len()
            && self.deadline().is_some_and(|at| at <= Instant::now())
    }

    pub(super) async fn ready(renderer: Option<&Self>) -> io::Result<Option<Turn>> {
        let Some(renderer) = renderer else {
            return std::future::pending().await;
        };
        let terminal = &renderer.terminal;
        if terminal.state() == State::Pending {
            return terminal
                .started()
                .await
                .then_some(None)
                .ok_or_else(|| io::ErrorKind::BrokenPipe.into());
        }
        if terminal.running() && !renderer.waiting && renderer.paint_due() {
            return Ok(None);
        }
        tokio::select! {
            _ = terminal.revoked() => Err(io::ErrorKind::BrokenPipe.into()),
            result = terminal.writable(), if !renderer.prepared && renderer.sent < renderer.frame.len() => result.map(|()| None),
            turn = terminal.turn(), if renderer.waiting => Ok(Some(turn)),
        }
    }

    pub(super) fn resume(&mut self, screen: &mut VtScreen, turn: Option<Turn>) -> io::Result<()> {
        if let Some(turn) = turn {
            self.waiting = false;
            self.turn = Some(turn);
        }
        self.flush(screen)
    }

    pub(super) fn flush(&mut self, screen: &mut VtScreen) -> io::Result<()> {
        match self.terminal.state() {
            State::Pending => return Ok(()),
            State::Revoked => return Err(io::ErrorKind::BrokenPipe.into()),
            State::Active => {}
        }
        loop {
            if !self.prepared && self.sent < self.frame.len() {
                match self.terminal.write(&self.frame[self.sent..]) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => {
                        self.sent += n;
                        if self.sent == self.frame.len() {
                            self.turn = None;
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
                continue;
            }
            if !self.prepared && !(self.focused && self.paint_due()) {
                self.waiting = false;
                self.turn = None;
                return Ok(());
            }
            if self.turn.is_none() {
                self.turn = self.terminal.try_turn();
            }
            self.waiting = self.turn.is_none();
            if self.waiting {
                return Ok(());
            }
            if !self.prepared {
                self.begin_frame(screen)?;
                let ctx = self.context(screen);
                Compositor::draw_pane_rows(&mut self.canvas, &mut self.frame, ctx, true, 0)?;
                self.canvas.finish(&mut self.frame)?;
            }
            self.finish_frame(screen)?;
            self.prepared = false;
        }
    }

    fn context<'a>(&self, screen: &'a VtScreen) -> RenderPaneContext<'a> {
        let mut ctx =
            RenderPaneContext::from_config(&COLORS, self.rect, screen.grid(), None, 0, None, false);
        if screen.theme().is_some() {
            ctx.overrides = screen.color_overrides();
        }
        ctx
    }

    pub(super) async fn paint_unfocused(&mut self, screen: &mut VtScreen) -> io::Result<()> {
        if self.focused || !self.paint_due() || !self.terminal.running() {
            return Ok(());
        }
        self.begin_frame(screen)?;
        let ctx = self.context(screen);
        let budget = if Compositor::repaint_at_least(&self.canvas, &ctx, HEAVY_CELLS) {
            ROWS_PER_TURN
        } else {
            usize::MAX
        };
        let mut batch = RowBatch::new(budget);
        while !Compositor::draw_pane_batch(
            &mut self.canvas,
            &mut self.frame,
            &ctx,
            true,
            &mut batch,
        )? {
            tokio::task::yield_now().await;
            if !self.terminal.running() {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
        self.canvas.finish(&mut self.frame)?;
        self.prepared = true;
        self.flush(screen)
    }

    fn begin_frame(&mut self, screen: &mut VtScreen) -> io::Result<()> {
        let grid = screen.grid_mut();
        self.frame.clear();
        self.sent = 0;
        self.pacing.drew(Instant::now().into_std());
        Compositor::begin_sync(&mut self.frame)?;
        self.canvas
            .begin(self.rect.width, self.rect.y + self.rect.height, []);
        if let Some(hint) = grid.take_scroll().filter(|h| h.bottom < grid.rows) {
            let region = Rect::new(
                0,
                self.rect.y + hint.top as u16,
                self.rect.width,
                (hint.bottom - hint.top + 1) as u16,
            );
            self.canvas.scroll(&mut self.frame, region, hint.lines)?;
        }
        grid.stamp_rows();
        Ok(())
    }

    fn finish_frame(&mut self, screen: &VtScreen) -> io::Result<()> {
        let cursor = self.turn.as_mut().expect("frame owns the terminal turn");
        if self.focused {
            let grid = screen.grid();
            **cursor = Some((
                self.rect,
                grid.cursor.x,
                grid.cursor.y,
                grid.cursor.visible.then_some(grid.cursor_shape),
            ));
        }
        let (rect, x, y, shape) = cursor.unwrap_or((self.rect, 0, 0, None));
        Compositor::position_cursor(&mut self.frame, rect, x, y, shape)?;
        Compositor::end_sync(&mut self.frame)
    }
}

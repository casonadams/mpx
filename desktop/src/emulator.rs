//! One terminal model across the native GUI, daemon, TUI and captures.
//! The daemon answers terminal queries. Remote output here is presentation
//! only and can never ask the desktop to open a URL or set the clipboard.
use mpx::rex::workspace::{Frame, TerminalView};
use mpx::vt::{CellStyle, Color, Underline};
use nsh_base::{
    TerminalColor, TerminalCursor, TerminalEmulator, TerminalEmulatorEvent,
    TerminalEmulatorFactory, TerminalLine, TerminalModes, TerminalRun, TerminalSize, TerminalStyle,
};
use std::{cell::RefCell, rc::Rc};

pub const SCROLLBACK: u32 = TerminalView::SCROLLBACK as u32;
pub type Model = Rc<RefCell<TerminalView>>;

/// The NSH widget drives feed() and invalidation. Each keyed pane owns a
/// separate queue so snapshot and byte updates share exactly one ordering.
#[derive(Clone)]
pub struct Pending {
    pub frames: Rc<RefCell<Vec<Frame>>>,
    pub model: Model,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            frames: Default::default(),
            model: Rc::new(RefCell::new(TerminalView::new(
                1,
                1,
                TerminalView::SCROLLBACK,
            ))),
        }
    }
}

pub fn factory(pending: Pending) -> TerminalEmulatorFactory {
    TerminalEmulatorFactory::new(move |size, _| {
        pending.model.borrow_mut().fit(size.cols, size.rows);
        Box::new(Surface {
            pending: pending.clone(),
            title: String::new(),
            bell: false,
        })
    })
}

struct Surface {
    pending: Pending,
    title: String,
    bell: bool,
}

fn color(c: Color, palette: &crate::theme::Palette) -> TerminalColor {
    let slot = match c {
        Color::Rgb(r, g, b) => return TerminalColor::Rgb(r, g, b),
        Color::Indexed(n) => n,
        named => named.named_slot().unwrap_or(7),
    };
    match palette.ansi.get(usize::from(slot)) {
        Some(rgb) => {
            let [_, r, g, b] = rgb.to_be_bytes();
            TerminalColor::Rgb(r, g, b)
        }
        None => TerminalColor::Indexed(slot),
    }
}

fn style(cell: CellStyle, palette: &crate::theme::Palette) -> TerminalStyle {
    let mut s = TerminalStyle::default();
    s.fg = cell.fg.map(|c| color(c, palette));
    s.bg = cell.bg.map(|c| color(c, palette));
    s.bold = cell.bold;
    s.dim = cell.faint;
    s.italic = cell.italic;
    s.inverse = cell.reverse;
    s.underline = cell.underline != Underline::None || cell.link.is_some();
    s.hidden = cell.conceal;
    s.strikethrough = cell.strike;
    s
}

impl TerminalEmulator for Surface {
    fn feed(&mut self, bytes: &[u8]) {
        let mut terminal = self.pending.model.borrow_mut();
        for frame in self.pending.frames.borrow_mut().drain(..) {
            self.bell |= terminal.apply(frame);
        }
        if !bytes.is_empty() {
            self.bell |= terminal.apply(Frame::Bytes(bytes.to_vec().into()));
        }
    }

    fn resize(&mut self, size: TerminalSize) {
        self.pending.model.borrow_mut().fit(size.cols, size.rows);
    }

    fn line_count(&self) -> usize {
        self.pending.model.borrow().viewport().lines
    }

    fn line(&self, index: usize) -> TerminalLine {
        let terminal = self.pending.model.borrow();
        let Some(cells) = terminal.screen().grid().line_cells(index) else {
            return TerminalLine::default();
        };
        let colors = terminal.screen().color_overrides();
        let palette = crate::theme::current();
        let mut runs: Vec<TerminalRun> = Vec::new();
        let mut previous = None;
        for cell in cells.iter() {
            if cell.is_wide_spacer() {
                continue;
            }
            if previous != Some(cell.style) {
                previous = Some(cell.style);
                let resolved = colors.map_or(cell.style, |c| c.style(cell.style));
                runs.push(TerminalRun::new(String::new(), style(resolved, palette)));
            }
            if let Some(run) = runs.last_mut() {
                cell.push_text(&mut run.text)
            }
        }
        TerminalLine::new(runs)
    }

    fn cursor(&self) -> Option<TerminalCursor> {
        let terminal = self.pending.model.borrow();
        let c = terminal.screen().grid().cursor;
        terminal.viewport().cursor(c.x as u16, c.y as u16)?;
        c.visible.then(|| self.cursor_position())
    }

    fn cursor_position(&self) -> TerminalCursor {
        let terminal = self.pending.model.borrow();
        let c = terminal.screen().grid().cursor;
        let mut point = TerminalCursor::default();
        point.col = c.x as u16;
        point.row = (c.y as u16).saturating_sub(terminal.viewport().first);
        point
    }

    fn take_events(&mut self) -> Vec<TerminalEmulatorEvent> {
        let mut events = Vec::new();
        let terminal = self.pending.model.borrow();
        let title = terminal.screen().title().unwrap_or_default();
        if self.title != title {
            self.title = title
                .chars()
                .filter(|ch| !ch.is_control())
                .take(200)
                .collect();
            events.push(TerminalEmulatorEvent::Title(self.title.clone()))
        }
        if std::mem::take(&mut self.bell) {
            events.push(TerminalEmulatorEvent::Bell)
        }
        events
    }

    fn modes(&self) -> TerminalModes {
        let m = self.pending.model.borrow().screen().modes();
        let mut modes = TerminalModes::default();
        modes.application_cursor = m.app_cursor;
        // Always ask the widget to mark pastes. terminal_data() can then
        // distinguish literal clipboard content from Ctrl and Alt keys and
        // apply the real pane's paste mode, including control filtering.
        modes.bracketed_paste = true;
        modes
    }
}

mod charset;
mod colors;
mod csi;
mod dcs;
pub(crate) mod flags;
mod metadata;
mod modes;
mod osc;
mod screen;
mod sgr;
mod size;

use vte::{Params, Perform};

use super::grid::Grid;
use crate::keys::TermModes;
use charset::Charsets;

pub(crate) use colors::PALETTE;
pub use colors::{ColorOverrides, Theme};
pub use screen::{Alert, VtScreen};

/// Program metadata produced only on the live screen. Replaying scrollback
/// must never update status, advertise a clipboard write, or resume a job.
#[derive(Debug, PartialEq, Eq)]
pub enum Report {
    Prompt,
    Reset,
    Status(Vec<u8>),
    Resume(Vec<u8>),
    Clipboard(Vec<u8>),
    Title(String),
    Directory(String),
    Bell,
    Notification {
        title: String,
        body: String,
    },
    Progress {
        state: &'static str,
        percent: Option<u8>,
    },
}

/// Alerts kept between drains; later ones are dropped, as a flood adds nothing a consumer can show.
const MAX_PENDING_ALERTS: usize = 64;

pub struct VtHandler {
    pub grid: Grid,
    pub responses: Vec<Vec<u8>>,
    pub passthroughs: Vec<Vec<u8>>,
    pub bg_color: Option<String>,
    hyperlink: fn(&str) -> Option<crate::vt::LinkId>,
    cell: Option<(u16, u16)>,
    modes: TermModes,
    /// Kitty keyboard flags the program pushed (`CSI > n u`), restored by `CSI < n u`.
    kitty_stack: Vec<u8>,
    /// A synchronized update (DEC 2026) the program has begun and not ended.
    sync_output: bool,
    title: Option<String>,
    alerts: Vec<Alert>,
    reports: Option<Vec<Report>>,
    last_char: Option<char>,
    /// A printable byte reached ground state in the current probe.
    printed: bool,
    dcs_buf: Option<Vec<u8>>,
    charsets: Charsets,
    metadata: metadata::Metadata,
    theme: Option<std::sync::Arc<Theme>>,
    long_palette: Option<bool>,
    /// The character sets DECSC saved, restored by DECRC.
    saved_charsets: Option<Charsets>,
}

impl VtHandler {
    fn report(&mut self, build: impl FnOnce() -> Report) {
        if let Some(reports) = &mut self.reports
            && reports.len() < MAX_PENDING_ALERTS
        {
            reports.push(build());
        }
    }

    fn raise(&mut self, alert: Alert) {
        if self.alerts.len() < MAX_PENDING_ALERTS {
            self.alerts.push(alert);
        }
    }

    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            grid: Grid::new(cols, rows),
            responses: Vec::new(),
            passthroughs: Vec::new(),
            bg_color: None,
            hyperlink: crate::vt::LinkId::intern,
            cell: None,
            modes: TermModes::default(),
            kitty_stack: Vec::new(),
            sync_output: false,
            title: None,
            alerts: Vec::new(),
            reports: None,
            last_char: None,
            printed: false,
            dcs_buf: None,
            charsets: Charsets::default(),
            metadata: metadata::Metadata::default(),
            theme: None,
            long_palette: None,
            saved_charsets: None,
        }
    }

    /// DECSC: the grid's cursor state and the character sets.
    fn save_cursor(&mut self) {
        self.grid.save_cursor();
        self.saved_charsets = Some(self.charsets);
        self.metadata.saved_protected = self.metadata.protected;
    }

    /// DECRC: what `save_cursor` saved, or the defaults when nothing was.
    fn restore_cursor(&mut self) {
        self.grid.restore_cursor();
        self.charsets = self.saved_charsets.unwrap_or_default();
        self.metadata.protected = self.metadata.saved_protected;
    }

    fn reverse_index(&mut self) {
        if self.grid.cursor.y <= self.grid.scroll_top {
            self.grid.scroll_down(1);
        } else {
            self.grid.cursor.y -= 1;
        }
    }

    fn full_reset(&mut self) {
        self.report(|| Report::Reset);
        self.grid.reset();
        self.modes = TermModes::default();
        self.kitty_stack.clear();
        self.sync_output = false;
        self.title = None;
        self.bg_color = None;
        self.dcs_buf = None;
        self.last_char = None;
        self.charsets = Charsets::default();
        self.saved_charsets = None;
        self.metadata = metadata::Metadata::default();
    }
}

/// CSI forms with a private intermediate (`CSI > 4;2 m`, `CSI ? 6 n`) share finals with SGR,
/// cursor restore and DSR but mean something else, so only `c`, `h` and `l` may carry one.
fn is_private_form(intermediates: &[u8], action: char) -> bool {
    !intermediates.is_empty() && !matches!(action, 'c' | 'h' | 'l')
}

impl Perform for VtHandler {
    fn print(&mut self, c: char) {
        self.printed = true;
        let c = self.charsets.translate(c);
        self.last_char = Some(c);
        self.grid.put_char(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' | 0x0B | 0x0C => self.grid.newline(),
            b'\r' => self.grid.carriage_return(),
            0x07 => {
                self.raise(Alert::Bell);
                self.report(|| Report::Bell);
            }
            0x08 => self.grid.backspace(),
            0x0E => self.charsets.shift_g1(true),
            0x0F => self.charsets.shift_g1(false),
            b'\t' => self.grid.tab_forward(1),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        if intermediates == b"\"" && action == 'q' {
            // DECSCA sets the cursor's protection attribute.
            self.metadata.protected = params.iter().next().is_some_and(|p| p.first() == Some(&1));
            return;
        }
        if intermediates == b" " && action == 'q' {
            self.csi_cursor_shape(params);
            return;
        }
        if action == 'p' && matches!(intermediates, b"$" | b"?$") {
            if let Some(p) = params.iter().next() {
                self.query_mode(intermediates == b"$", p[0]);
            }
            return;
        }
        if action == 'n'
            && intermediates == b"?"
            && self.theme.is_some()
            && params.iter().next().is_some_and(|p| p == [996])
        {
            self.responses.push(self.scheme_report().to_vec());
            return;
        }
        if self.keyboard_csi(params, intermediates, action)
            || is_private_form(intermediates, action)
        {
            return;
        }
        match action {
            'm' => self.handle_sgr(params),
            'H' | 'f' | 'A' | 'B' | 'C' | 'D' => self.csi_cursor_move(action, params),
            'J' | 'K' => self.csi_erase(action, params),
            'S' | 'T' | 'M' | 'L' => self.csi_scroll(action, params),
            's' => self.csi_save_cursor(params),
            'u' => self.csi_restore_cursor(),
            't' => {
                if let Some(p) = params.iter().next() {
                    self.query_size(p[0]);
                }
            }
            'n' => self.csi_device_status(params),
            'c' => self.csi_device_attributes(intermediates),
            'h' | 'l' => self.csi_set_mode(action, intermediates, params),
            'r' => self.csi_set_margins(params),
            _ => self.handle_csi_cursor_edit(action, params),
        }
    }

    fn hook(&mut self, _params: &Params, _intermediates: &[u8], ignore: bool, action: char) {
        if !ignore {
            self.dcs_hook(action);
        }
    }

    fn put(&mut self, byte: u8) {
        self.dcs_put(byte);
    }

    fn unhook(&mut self) {
        self.dcs_unhook();
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        if self.theme.is_some() && params.len() == 16 && params[0] == b"4" {
            self.long_palette = Some(bell_terminated);
        } else {
            self.handle_osc(params, bell_terminated);
        }
    }

    fn terminated(&self) -> bool {
        self.long_palette.is_some()
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore {
            return;
        }
        if self.charsets.designate(intermediates, byte) {
            return;
        }
        match (intermediates, byte) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'c') => self.full_reset(),
            ([], b'M') => self.reverse_index(),
            ([], b'D') => self.grid.newline(),
            ([], b'E') => {
                self.grid.carriage_return();
                self.grid.newline();
            }
            ([], b'H') => self.grid.set_tab_stop(),
            ([], b'=' | b'>') => self.remember_mode(false, 66, byte == b'='),
            (b"#", b'8') => self.grid.align_test(),
            _ => {}
        }
    }
}

//! ANSI and DEC mode bits shared by the terminal report and screen
//! snapshots. The bit positions are part of the snapshot v1 wire format.
use super::{VtHandler, VtScreen};
use crate::keys::MouseTracking;

pub(crate) const DEFAULT_MODES: u64 = 0x0040_6400_2204;
const ANSI_COUNT: usize = 4;
const MODES: [(&str, u16); 43] = [
    ("disable_keyboard", 2),
    ("insert", 4),
    ("send_receive_mode", 12),
    ("linefeed", 20),
    ("cursor_keys", 1),
    ("132_column", 3),
    ("slow_scroll", 4),
    ("reverse_colors", 5),
    ("origin", 6),
    ("wraparound", 7),
    ("autorepeat", 8),
    ("mouse_event_x10", 9),
    ("cursor_blinking", 12),
    ("cursor_visible", 25),
    ("enable_mode_3", 40),
    ("reverse_wrap", 45),
    ("alt_screen_legacy", 47),
    ("keypad_keys", 66),
    ("backarrow_key_mode", 67),
    ("enable_left_and_right_margin", 69),
    ("mouse_event_normal", 1000),
    ("mouse_event_button", 1002),
    ("mouse_event_any", 1003),
    ("focus_event", 1004),
    ("mouse_format_utf8", 1005),
    ("mouse_format_sgr", 1006),
    ("mouse_alternate_scroll", 1007),
    ("mouse_format_urxvt", 1015),
    ("mouse_format_sgr_pixels", 1016),
    ("ignore_keypad_with_numlock", 1035),
    ("alt_esc_prefix", 1036),
    ("alt_sends_escape", 1039),
    ("reverse_wrap_extended", 1045),
    ("alt_screen", 1047),
    ("save_cursor", 1048),
    ("alt_screen_save_cursor_clear_enter", 1049),
    ("bracketed_paste", 2004),
    ("synchronized_output", 2026),
    ("grapheme_cluster", 2027),
    ("report_color_scheme", 2031),
    ("report_visibility", 2033),
    ("in_band_size_reports", 2048),
    ("kitty_paste_events", 5522),
];

fn assign(bits: &mut u64, i: usize, set: bool) {
    let mask = 1 << i;
    if set { *bits |= mask } else { *bits &= !mask }
}

fn mode_index(ansi: bool, number: u16) -> Option<usize> {
    let (start, modes) = if ansi {
        (0, &MODES[..ANSI_COUNT])
    } else {
        (ANSI_COUNT, &MODES[ANSI_COUNT..])
    };
    modes
        .binary_search_by_key(&number, |(_, code)| *code)
        .ok()
        .map(|i| start + i)
}

impl VtHandler {
    // Save modes without dedicated fields too, so a VT capture can replay
    // the program's choices in another terminal. No side effects here.
    pub(super) fn remember_mode(&mut self, ansi: bool, number: u16, set: bool) {
        if let Some(index) = mode_index(ansi, number) {
            assign(&mut self.metadata.modes, index, set);
        }
    }

    pub(super) fn mode(&self, ansi: bool, number: u16) -> Option<bool> {
        mode_index(ansi, number).map(|i| self.mode_bits() & (1 << i) != 0)
    }

    pub(super) fn query_mode(&mut self, ansi: bool, number: u16) {
        // DECRQM uses the same mode numbers and live bits as snapshots.
        let prefix = if ansi { "" } else { "?" };
        let status = match self.mode(ansi, number) {
            Some(true) => 1,
            Some(false) => 2,
            None => 0,
        };
        self.responses
            .push(format!("\x1b[{prefix}{number};{status}$y").into_bytes());
    }

    /// Read model-owned modes directly. A decoded snapshot or a restored
    /// cursor may have changed them without a CSI h/l sequence.
    fn mode_bits(&self) -> u64 {
        let mut bits = self.metadata.modes;
        let m = self.modes;
        let g = &self.grid;
        let mouse = m.mouse_tracking;
        for (bit, set) in [
            (1, g.insert_mode),
            (4, m.app_cursor),
            (8, g.origin_mode),
            (9, g.autowrap),
            (11, mouse == MouseTracking::PressOnly),
            (13, g.cursor.visible),
            (19, g.lr_margins),
            (20, mouse == MouseTracking::X10),
            (21, mouse == MouseTracking::ButtonEvent),
            (22, mouse == MouseTracking::AnyEvent),
            (23, m.focus_events),
            (36, m.bracketed_paste),
            (37, self.sync_output),
        ] {
            assign(&mut bits, bit, set);
        }
        // Several format bits can be set. The most recent one controls
        // encoding while DECRQM still reports each requested flag.
        use crate::keys::MouseFormat;
        match m.mouse_format {
            MouseFormat::X10 => (),
            MouseFormat::Utf8 => assign(&mut bits, 24, true),
            MouseFormat::Sgr => assign(&mut bits, 25, true),
            MouseFormat::Urxvt => assign(&mut bits, 27, true),
            MouseFormat::SgrPixels => assign(&mut bits, 28, true),
        }
        if !g.alternate_screen() {
            bits &= !((1 << 16) | (1 << 33) | (1 << 35));
        } else if bits & ((1 << 16) | (1 << 33)) == 0 {
            bits |= 1 << 35;
        }
        bits
    }
}

impl VtScreen {
    pub(crate) fn mode_bits(&self) -> u64 {
        self.handler.mode_bits()
    }
    pub(crate) fn settings(
        &self,
    ) -> impl Iterator<Item = (&'static str, u16, bool, bool, bool)> + use<> {
        let flags = self.mode_bits();
        MODES.iter().enumerate().map(move |(i, &(name, n))| {
            let mask = 1 << i;
            (
                name,
                n,
                i < ANSI_COUNT,
                flags & mask != 0,
                DEFAULT_MODES & mask != 0,
            )
        })
    }
}

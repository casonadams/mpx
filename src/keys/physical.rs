//! Physical key reports carry both a scan-code name and committed text.
//! Keep them together until the pane actor knows the current keyboard
//! protocol. Reconstructing an event from its text loses releases, the
//! keyboard layout, consumed modifiers and composition state.
use super::TermModes;
use super::kitty::{KITTY_ALL_KEYS, KITTY_ALTERNATES, KITTY_EVENTS, KITTY_TEXT, encode_u};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const SHIFT: u8 = 1;
const ALT: u8 = 2;
const CTRL: u8 = 4;
const SUPER: u8 = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    #[default]
    Press,
    Repeat,
    Release,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalKey {
    key: String,
    #[serde(default)]
    action: Action,
    #[serde(default)]
    text: String,
    #[serde(default)]
    mods: String,
    #[serde(default)]
    consumed_mods: String,
    #[serde(default)]
    unshifted_codepoint: i32,
    #[serde(default)]
    composing: bool,
}

/// Keep keyboard and paste events ordered with application mode changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhysicalInput {
    Key(PhysicalKey),
    Paste(String),
    Focus(bool),
}

impl PhysicalInput {
    pub fn encode(&self, modes: &TermModes) -> Vec<u8> {
        match self {
            Self::Key(key) => key.encode(modes),
            Self::Paste(text) => super::terminal_paste(text, modes),
            Self::Focus(active) if modes.focus_events => super::focus_event(*active).to_vec(),
            Self::Focus(_) => Vec::new(),
        }
    }
}

fn modifiers(value: &str) -> u8 {
    value.split(['+', ' ', ',', '|']).fold(0, |flags, name| {
        flags
            | match name {
                "ctrl" | "control" => CTRL,
                "shift" => SHIFT,
                "alt" | "option" => ALT,
                "super" | "cmd" => SUPER,
                _ => 0,
            }
    })
}

// The physical positions are independent of the user's keyboard layout.
// Use the same vocabulary for discovery and validating incoming reports.
pub fn physical_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = "unidentified backquote backslash bracket_left bracket_right comma equal
            intl_backslash intl_ro intl_yen minus period quote semicolon slash alt_left alt_right
            backspace caps_lock context_menu control_left control_right enter meta_left meta_right
            shift_left shift_right space tab convert kana_mode non_convert delete end help home
            insert page_down page_up arrow_down arrow_left arrow_right arrow_up num_lock
            numpad_add numpad_backspace numpad_clear numpad_clear_entry numpad_comma
            numpad_decimal numpad_divide numpad_enter numpad_equal numpad_memory_add
            numpad_memory_clear numpad_memory_recall numpad_memory_store numpad_memory_subtract
            numpad_multiply numpad_paren_left numpad_paren_right numpad_subtract numpad_separator
            numpad_up numpad_down numpad_right numpad_left numpad_begin numpad_home numpad_end
            numpad_insert numpad_delete numpad_page_up numpad_page_down escape fn fn_lock
            print_screen scroll_lock pause browser_back browser_favorites browser_forward browser_home
            browser_refresh browser_search browser_stop eject launch_app_1 launch_app_2 launch_mail
            media_play_pause media_select media_stop media_track_next media_track_previous power sleep
            audio_volume_down audio_volume_mute audio_volume_up wake_up copy cut paste"
            .split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        names.extend(('a'..='z').map(|c| format!("key_{c}")));
        names.extend((1..=25).map(|n| format!("f{n}")));
        for d in 0..10 {
            names.push(format!("digit_{d}"));
            names.push(format!("numpad_{d}"));
        }
        names.sort_unstable();
        names
    })
}

fn base_char(name: &str) -> Option<char> {
    Some(match name {
        "space" => ' ',
        "backquote" => '\x60',
        "backslash" => '\\',
        "bracket_left" => '[',
        "bracket_right" => ']',
        "comma" => ',',
        "equal" | "numpad_equal" => '=',
        "minus" | "numpad_subtract" => '-',
        "period" | "numpad_decimal" => '.',
        "quote" => '\'',
        "semicolon" => ';',
        "slash" | "numpad_divide" => '/',
        "numpad_add" => '+',
        "numpad_multiply" => '*',
        _ => name
            .strip_prefix("key_")
            .or_else(|| name.strip_prefix("digit_"))
            .or_else(|| name.strip_prefix("numpad_").filter(|n| n.len() == 1))?
            .chars()
            .next()?,
    })
}

impl PhysicalKey {
    pub fn valid(&self) -> bool {
        physical_names().binary_search(&self.key).is_ok()
    }

    fn unshifted(&self) -> Option<char> {
        char::from_u32(self.unshifted_codepoint as u32).filter(|c| !c.is_control())
    }

    pub fn encode(&self, modes: &TermModes) -> Vec<u8> {
        if self.composing
            || (self.action == Action::Release && modes.kitty_keys & KITTY_EVENTS == 0)
        {
            return Vec::new();
        }
        let held = modifiers(&self.mods);
        let consumed = if self.text.is_empty() {
            0
        } else {
            modifiers(&self.consumed_mods)
        };
        // Option is often consumed by a keyboard layout to produce an
        // accent. It then has no Alt/Meta meaning for the terminal.
        let mods = held & !(consumed & ALT);
        if modes.kitty_keys != 0 {
            self.extended(modes.kitty_keys, mods, held & !consumed)
        } else {
            self.legacy(modes, mods)
        }
    }
}

fn f_number(key: &str) -> Option<u8> {
    key.strip_prefix('f')?
        .parse()
        .ok()
        .filter(|n| (1..=25).contains(n))
}

fn control(key: &str) -> Option<u8> {
    match key {
        "backspace" => Some(127),
        "tab" => Some(9),
        "enter" => Some(13),
        "escape" => Some(27),
        _ => None,
    }
}

// Cursor, edit and function keys retain their CSI final bytes in both
// protocols. In application mode only unmodified cursor keys use SS3.
fn function(key: &str, mods: u8, event: u8, app: bool, kitty: bool) -> Option<Vec<u8>> {
    let (n, suffix, ss3) = match key {
        "up" | "arrow_up" => (1, 'A', app),
        "down" | "arrow_down" => (1, 'B', app),
        "right" | "arrow_right" => (1, 'C', app),
        "left" | "arrow_left" => (1, 'D', app),
        "begin" => (1, 'E', app),
        "end" => (1, 'F', app),
        "home" => (1, 'H', app),
        "insert" => (2, '~', false),
        "delete" => (3, '~', false),
        "page_up" => (5, '~', false),
        "page_down" => (6, '~', false),
        "help" if !kitty => (28, '~', false),
        "context_menu" if !kitty => (29, '~', false),
        _ => match f_number(key)? {
            3 if kitty || mods != 0 => (13, '~', false),
            n @ 1..=4 => (1, char::from(b'O' + n), !kitty),
            n @ 5..=12 => (
                [15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)],
                '~',
                false,
            ),
            n if !kitty => (
                [25, 26, 28, 29, 31, 32, 33, 34, 42, 43, 44, 45, 46][usize::from(n - 13)],
                '~',
                false,
            ),
            _ => return None,
        },
    };
    let event = if suffix == '~' && event == 1 {
        0
    } else {
        event
    };
    Some(if event != 0 {
        format!("\x1b[{n};{}:{event}{suffix}", 1 + mods).into_bytes()
    } else if mods != 0 {
        format!("\x1b[{n};{}{suffix}", 1 + mods).into_bytes()
    } else if suffix == '~' {
        format!("\x1b[{n}~").into_bytes()
    } else {
        vec![27, if ss3 { b'O' } else { b'[' }, suffix as u8]
    })
}

fn alt(mods: u8, value: &[u8]) -> Vec<u8> {
    if mods & ALT == 0 {
        value.to_vec()
    } else {
        [b"\x1b", value].concat()
    }
}

fn modify(code: u32, mods: u8) -> Vec<u8> {
    format!("\x1b[27;{};{code}~", 1 + mods).into_bytes()
}

fn ctrl(ch: char) -> Option<u8> {
    match ch {
        'i' | 'm' => None, // Distinguish Ctrl-I/M from Tab and Enter.
        'a'..='z' => Some(ch as u8 & 31),
        ' ' | '@' | '2' => Some(0),
        '3' => Some(27),
        '\\' | '4' => Some(28),
        ']' | '5' => Some(29),
        '^' | '~' | '6' => Some(30),
        '_' | '/' | '7' => Some(31),
        '?' | '8' => Some(127),
        '0' | '1' | '9' => Some(ch as u8),
        _ => None,
    }
}

impl PhysicalKey {
    // Traditional terminals can send most Ctrl combinations as C0
    // bytes. Prefer the typed ASCII character, falling back to the key
    // position for layouts that supply no text or a non-ASCII glyph.
    fn control_bytes(&self, text: Option<char>, mods: u8) -> Option<Vec<u8>> {
        let shift = mods & SHIFT != 0;
        let ch = match text {
            Some('@') if shift => None,
            Some(c) if !shift && c.is_ascii_uppercase() => self.unshifted(),
            Some(c) if c.is_ascii() => Some(c),
            _ if !shift => base_char(&self.key),
            _ => None,
        };
        let byte = ch.and_then(ctrl);
        if let Some(c) = byte {
            return Some(alt(mods, &[c]));
        }
        let c = text?;
        let code = if shift { c.to_ascii_lowercase() } else { c };
        let mods = if Some(code) == self.unshifted() {
            mods
        } else {
            mods & !SHIFT
        };
        Some(encode_u(
            code.into(),
            None,
            None,
            1 + mods,
            0,
            std::iter::empty(),
        ))
    }

    fn legacy(&self, modes: &TermModes, mods: u8) -> Vec<u8> {
        let key = self.key.as_str();
        if let Some(pad) = key.strip_prefix("numpad_") {
            if pad == "enter" {
                return vec![13];
            }
            if pad != "equal"
                && let Some(c) = base_char(key)
            {
                return vec![c as u8];
            }
            if let Some(seq) = function(pad, mods, 0, modes.app_cursor, false) {
                return seq;
            }
        } else if let Some(seq) = function(key, mods, 0, modes.app_cursor, false) {
            return seq;
        }
        let modify_all = modes.modify_other_keys == 2;
        if let Some(c) = control(key) {
            return match (c, mods) {
                (127, CTRL) => vec![8],
                (127, _) if !modify_all => alt(mods, &[if mods & CTRL != 0 { 8 } else { 127 }]),
                (9, SHIFT) if !modify_all => b"\x1b[Z".to_vec(),
                (_, 0) => vec![c],
                (_, ALT) if !modify_all => vec![27, c],
                _ => modify(c.into(), mods),
            };
        }
        let text = self.text.parse::<char>().ok();
        if modify_all
            && mods != 0
            && let Some(c) = text
            && (mods != SHIFT || matches!(c, ' ' | '@'..='~'))
        {
            return modify(c as u32, mods);
        }
        if mods & CTRL != 0
            && let Some(bytes) = self.control_bytes(text, mods)
        {
            return bytes;
        }
        if mods & ALT != 0 {
            let ch = text.filter(char::is_ascii).or_else(|| self.unshifted());
            if let Some(c) = ch {
                return alt(mods, c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            if !self.text.is_empty() {
                return alt(mods, self.text.as_bytes());
            }
        }
        if mods & SUPER != 0 {
            return Vec::new();
        }
        self.text.as_bytes().to_vec()
    }
}

// Kitty assigns private-use Unicode codepoints to non-text keys. The
// navigation and F1..F12 sequences are handled by function() above.
fn kitty_code(key: &str, full: bool) -> Option<u32> {
    if let Some(c) = control(key) {
        return Some(c.into());
    }
    if let Some(n) = f_number(key).filter(|n| *n >= 13) {
        return Some(57363 + u32::from(n));
    }
    if let Some(pad) = key.strip_prefix("numpad_") {
        if let Ok(n @ 0..=9) = pad.parse::<u32>() {
            return Some(57399 + n);
        }
        let tail = [
            "decimal",
            "divide",
            "multiply",
            "subtract",
            "add",
            "enter",
            "equal",
            "separator",
            "left",
            "right",
            "up",
            "down",
            "page_up",
            "page_down",
            "home",
            "end",
            "insert",
            "delete",
            "begin",
        ];
        return tail
            .iter()
            .position(|s| *s == pad)
            .map(|n| 57409 + n as u32);
    }
    Some(match key {
        "caps_lock" if full => 57358,
        "scroll_lock" => 57359,
        "num_lock" if full => 57360,
        "print_screen" => 57361,
        "pause" => 57362,
        "shift_left" if full => 57441,
        "control_left" if full => 57442,
        "alt_left" if full => 57443,
        "meta_left" if full => 57444,
        "shift_right" if full => 57447,
        "control_right" if full => 57448,
        "alt_right" if full => 57449,
        "meta_right" if full => 57450,
        _ => return None,
    })
}

impl PhysicalKey {
    fn extended(&self, flags: u8, mods: u8, unconsumed: u8) -> Vec<u8> {
        let full = flags & KITTY_ALL_KEYS != 0;
        let release = self.action == Action::Release;
        let event = if flags & KITTY_EVENTS == 0 {
            0
        } else {
            match self.action {
                Action::Press => 1,
                Action::Repeat => 2,
                Action::Release => 3,
            }
        };
        if !full && release && matches!(self.key.as_str(), "enter" | "backspace" | "tab") {
            return Vec::new();
        }
        if !full && unconsumed == 0 && !release {
            if let Some(c) = control(&self.key).filter(|c| *c != 27) {
                return vec![c];
            }
            if !self.text.is_empty() {
                return self.text.as_bytes().to_vec();
            }
        }
        if let Some(seq) = function(&self.key, mods, event, false, true) {
            return seq;
        }
        let unshifted = self.unshifted();
        let Some(code) = kitty_code(&self.key, full).or_else(|| unshifted.map(u32::from)) else {
            return if release {
                Vec::new()
            } else {
                self.text.as_bytes().to_vec()
            };
        };
        let alternates = flags & KITTY_ALTERNATES != 0;
        let shifted = self
            .text
            .chars()
            .next()
            .filter(|c| alternates && mods & SHIFT != 0 && !c.is_control() && u32::from(*c) != code)
            .map(u32::from);
        let base = base_char(&self.key)
            .filter(|c| {
                alternates
                    && Some(*c) != unshifted
                    && !self.text.starts_with(*c)
                    && u32::from(*c) != code
            })
            .map(u32::from);
        let text = if !release && flags & KITTY_TEXT != 0 && mods & (CTRL | ALT | SUPER) == 0 {
            self.text.as_str()
        } else {
            ""
        };
        encode_u(
            code,
            shifted,
            base,
            1 + mods,
            if event == 1 { 0 } else { event },
            text.chars().filter(|c| !c.is_control()),
        )
    }
}

//! Decode raw terminal input without assuming a read ends at a key boundary.
use std::collections::VecDeque;
use termina::{Parser, event as term};

use crate::keys::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

const START: &[u8] = b"\x1b[200~";
const END: &[u8] = b"\x1b[201~";
const MAX_CONTROL: usize = 256;

#[derive(Default)]
pub struct InputDecoder {
    parser: Parser,
    pending: Vec<u8>,
    pasting: bool,
    events: VecDeque<Event>,
}

impl InputDecoder {
    /// It is safe to let another reader take the next key only between
    /// events, after all already-decoded keys have been applied.
    pub fn idle(&self) -> bool {
        self.pending.is_empty() && !self.pasting && self.events.is_empty()
    }

    pub fn pop(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub fn escape_pending(&self) -> bool {
        !self.pasting && self.pending == b"\x1b"
    }

    pub fn finish_escape(&mut self) {
        if self.escape_pending() {
            self.pending.clear();
            self.events
                .push_back(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        }
    }

    /// Keep bracketed paste out of the escape parser. In particular a
    /// prefix, OSC or mouse report in pasted text is never a local action.
    pub fn push(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        for &byte in bytes {
            if self.pasting {
                self.paste(byte)?;
                continue;
            }
            if byte == 0x1b && !self.string_control() {
                // Two rapid Esc presses, or Esc immediately before a
                // paste. The second Esc starts the next sequence.
                self.finish_escape();
                self.pending.clear();
            }
            self.pending.push(byte);
            if self.pending.len() > MAX_CONTROL {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            if self.pending == START {
                self.pending.clear();
                self.pasting = true;
            } else if self.string_control() {
                // Late OSC / DCS replies aren't keystrokes.
                if byte == 7 || self.pending.ends_with(b"\x1b\\") {
                    self.pending.clear();
                }
            } else if complete(&self.pending) {
                self.decode();
                self.pending.clear();
            }
        }
        Ok(())
    }

    fn string_control(&self) -> bool {
        matches!(self.pending.as_slice(), [0x1b, b']' | b'P', ..])
    }

    fn paste(&mut self, byte: u8) -> std::io::Result<()> {
        self.pending.push(byte);
        if self.pending.ends_with(END) {
            self.pending.truncate(self.pending.len() - END.len());
            let text = String::from_utf8(std::mem::take(&mut self.pending))
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            self.events.push_back(Event::Paste(text));
            self.pasting = false;
        } else if self.pending.len() > crate::wire::MAX_FRAME {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    fn decode(&mut self) {
        if !valid_control(&self.pending) {
            return;
        }
        // A malformed or unknown control must not leave parser state
        // inside the next key or turn its tail into a local shortcut.
        self.parser.parse(&self.pending, false);
        if let Some(event) = self.parser.pop()
            && self.parser.pop().is_none()
        {
            if let Some(event) = translate(event) {
                self.events.push_back(event);
            }
        } else {
            self.parser = Parser::default();
        }
    }
}

fn complete(bytes: &[u8]) -> bool {
    match bytes {
        [0x1b] | [0x1b, b'[' | b'O'] | [0x1b, b'[', b'['] => false,
        [0x1b, b'[', b'M', ..] => bytes.len() == 6, // X10 mouse
        [0x1b, b'[', ..] => matches!(bytes.last(), Some(0x40..=0x7e)),
        _ => !std::str::from_utf8(bytes).is_err_and(|e| e.error_len().is_none()),
    }
}

fn valid_control(bytes: &[u8]) -> bool {
    let [0x1b, b'[', params @ .., end] = bytes else {
        return std::str::from_utf8(bytes).is_ok();
    };
    if params.starts_with(b"M") {
        return params[1..].iter().all(|&byte| byte >= 32) && *end > 32;
    }
    // SGR and rxvt send one-based coordinates. Reject zeros before
    // the terminal parser converts them to zero-based positions.
    if matches!(end, b'M' | b'm') {
        let fields = params.strip_prefix(b"<").unwrap_or(params);
        let mut fields = fields.split(|&b| b == b';');
        let positive = |v: &[u8]| v.iter().all(u8::is_ascii_digit) && v.iter().any(|&b| b != b'0');
        return fields
            .next()
            .is_some_and(|b| !b.is_empty() && b.iter().all(u8::is_ascii_digit))
            && fields.next().is_some_and(positive)
            && fields.next().is_some_and(positive)
            && fields.next().is_none();
    }
    params == b"["
        || params
            .iter()
            .all(|b| b.is_ascii_digit() || matches!(b, b';' | b':'))
}

fn translate(event: term::Event) -> Option<Event> {
    Some(match event {
        term::Event::FocusIn => Event::FocusGained,
        term::Event::FocusOut => Event::FocusLost,
        term::Event::Paste(text) => Event::Paste(text),
        term::Event::Mouse(m) => Event::Mouse(mouse(m)),
        term::Event::Key(key) => Event::Key(KeyEvent::new_with_kind(
            code(key.code)?,
            modifiers(key.modifiers),
            match key.kind {
                term::KeyEventKind::Press => KeyEventKind::Press,
                term::KeyEventKind::Repeat => KeyEventKind::Repeat,
                term::KeyEventKind::Release => KeyEventKind::Release,
            },
        )),
        _ => return None,
    })
}

fn code(code: term::KeyCode) -> Option<KeyCode> {
    use term::KeyCode as K;
    Some(match code {
        K::Char(c) => KeyCode::Char(c),
        K::Enter => KeyCode::Enter,
        K::Escape => KeyCode::Esc,
        K::Tab => KeyCode::Tab,
        K::BackTab => KeyCode::BackTab,
        K::Backspace => KeyCode::Backspace,
        K::Up => KeyCode::Up,
        K::Down => KeyCode::Down,
        K::Left => KeyCode::Left,
        K::Right => KeyCode::Right,
        K::Home => KeyCode::Home,
        K::End => KeyCode::End,
        K::PageUp => KeyCode::PageUp,
        K::PageDown => KeyCode::PageDown,
        K::Insert => KeyCode::Insert,
        K::Delete => KeyCode::Delete,
        K::Function(n) => KeyCode::F(n),
        _ => return None,
    })
}

fn modifiers(mods: term::Modifiers) -> KeyModifiers {
    [
        (term::Modifiers::SHIFT, KeyModifiers::SHIFT),
        (term::Modifiers::CONTROL, KeyModifiers::CONTROL),
        (term::Modifiers::ALT, KeyModifiers::ALT),
        (term::Modifiers::SUPER, KeyModifiers::SUPER),
        (term::Modifiers::HYPER, KeyModifiers::HYPER),
        (term::Modifiers::META, KeyModifiers::META),
    ]
    .into_iter()
    .filter(|(theirs, _)| mods.contains(*theirs))
    .fold(KeyModifiers::NONE, |all, (_, ours)| all | ours)
}

fn mouse(m: term::MouseEvent) -> MouseEvent {
    use term::MouseEventKind as M;
    let button = |b| match b {
        term::MouseButton::Left => MouseButton::Left,
        term::MouseButton::Right => MouseButton::Right,
        term::MouseButton::Middle => MouseButton::Middle,
    };
    let kind = match m.kind {
        M::Down(b) => MouseEventKind::Down(button(b)),
        M::Up(b) => MouseEventKind::Up(button(b)),
        M::Drag(b) => MouseEventKind::Drag(button(b)),
        M::Moved => MouseEventKind::Moved,
        M::ScrollDown => MouseEventKind::ScrollDown,
        M::ScrollUp => MouseEventKind::ScrollUp,
        M::ScrollLeft => MouseEventKind::ScrollLeft,
        M::ScrollRight => MouseEventKind::ScrollRight,
    };
    MouseEvent {
        kind,
        column: m.column,
        row: m.row,
        modifiers: modifiers(m.modifiers),
    }
}

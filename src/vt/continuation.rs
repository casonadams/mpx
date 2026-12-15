//! Unfinished parser input at a checkpoint. Derive this only when attaching,
//! from the same complete-character offset used for the live output stream.
//! The grid already accounts for every completed command and C0 effect.
use crate::buffer::RingBuffer;

const MAX: usize = 1 << 20;

#[derive(Default)]
pub struct Continuation(String);

impl Continuation {
    pub fn capture(log: &RingBuffer) -> Self {
        let tail = log.last_suffix(0x1b, MAX);
        // Most delimiters belong to completed commands. Stop at the
        // final byte instead of validating the text printed after it.
        let mut boundary = Boundary::Ground;
        boundary.advance(&tail);
        if boundary == Boundary::Ground {
            return Self::default();
        }
        let Ok(raw) = std::str::from_utf8(&tail) else {
            return Self::default();
        };
        if valid(raw.as_bytes()) {
            return Self(raw.to_owned());
        }
        // C0 actions interspersed with CSI parameters or ESC intermediates
        // have already happened. Never execute e.g. a bell twice. CAN and
        // SUB abort the sequence. String payloads have their own semantics.
        if raw.len() > 1
            && !matches!(raw.as_bytes()[1], b']' | b'P' | b'_' | b'^' | b'X')
            && !raw.contains(['\x18', '\x1a'])
            && raw.as_bytes()[1..].iter().any(|c| *c < 0x20)
        {
            let mut filtered = String::from("\x1b");
            filtered.extend(raw[1..].chars().filter(|&c| c >= ' '));
            if valid(filtered.as_bytes()) {
                return Self(filtered);
            }
        }
        Self::default()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A nonempty record must start with exactly one unfinished sequence or
/// the initial bytes of a single unfinished UTF-8 scalar. A remote record
/// must not print text, dispatch a command, or repeat any side effects.
pub fn valid(bytes: &[u8]) -> bool {
    if bytes.len() > MAX {
        return false;
    }
    match bytes {
        [] | [0x1b] => true,
        [0x1b, b'[', tail @ ..] => tail.iter().all(|c| (0x20..=0x3f).contains(c)),
        [0x1b, b']', tail @ ..] => !tail.iter().any(|c| matches!(c, 7 | 0x18 | 0x1a | 0x1b)),
        [0x1b, b'P', tail @ ..] => !tail.iter().any(|c| matches!(c, 0x18 | 0x1a | 0x1b)),
        [0x1b, b'_' | b'X' | b'^', tail @ ..] => !tail
            .iter()
            .any(|c| matches!(c, 0x18 | 0x1a | 0x1b | 0x80..=0x9f)),
        [0x1b, tail @ ..] => tail.iter().all(|c| (0x20..=0x2f).contains(c)),
        _ => {
            bytes.len() <= 3
                && std::str::from_utf8(bytes)
                    .is_err_and(|error| error.valid_up_to() == 0 && error.error_len().is_none())
        }
    }
}

/// Where to place stream controls without interrupting a VT command.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Boundary {
    #[default]
    Ground,
    Escape,
    Intermediate,
    Csi,
    Osc,
    String,
}

impl Boundary {
    pub fn at(log: &RingBuffer) -> Self {
        let mut boundary = Self::Ground;
        boundary.advance(&log.last_suffix(0x1b, MAX));
        boundary
    }

    pub fn advance(&mut self, mut bytes: &[u8]) {
        use Boundary::*;
        // ESC interrupts every sequence, including the first byte of ST.
        // Only its last occurrence can affect this chunk's final state.
        if let Some(start) = memchr::memrchr(0x1b, bytes) {
            *self = Escape;
            bytes = &bytes[start + 1..];
        } else if *self == Ground {
            return;
        }
        for &byte in bytes {
            *self = match (*self, byte) {
                (_, 0x18 | 0x1a) | (Osc, 7) => Ground,
                (Escape, b'[') => Csi,
                (Escape, b']') => Osc,
                (Escape, b'P' | b'_' | b'^' | b'X') => String,
                (Escape, 0x20..=0x2f) => Intermediate,
                (Escape | Intermediate, 0x30..=0x7e) | (Csi, 0x40..=0x7e) => Ground,
                (state, _) => state,
            };
            if *self == Ground {
                break;
            }
        }
    }
}

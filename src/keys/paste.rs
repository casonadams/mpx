use super::TermModes;

const PASTE_END: &str = "\x1b[201~";

/// Wraps text in `ESC[200~ … ESC[201~` when the program enabled bracketed paste; strips embedded end markers.
pub fn wrap_paste(text: &str, modes: &TermModes) -> Vec<u8> {
    paste_buffer_bytes(text, None, false, false, modes)
}

/// Bytes that paste a paste buffer. Line feeds become `separator` when given, else carriage
/// returns, which `raw` keeps as they are. Bracketed when `bracketed` is set or the program
/// enabled bracketed paste.
pub fn paste_buffer_bytes(
    text: &str,
    separator: Option<&str>,
    raw: bool,
    bracketed: bool,
    modes: &TermModes,
) -> Vec<u8> {
    let body = match separator {
        Some(separator) => text.replace("\r\n", "\n").replace('\n', separator),
        None if raw => text.to_owned(),
        None => text.replace("\r\n", "\r").replace('\n', "\r"),
    };
    if !(bracketed || modes.bracketed_paste) {
        return body.into_bytes();
    }
    bracket(&body)
}

fn bracket(text: &str) -> Vec<u8> {
    let mut body = text.to_owned();
    while body.contains(PASTE_END) {
        body = body.replace(PASTE_END, "");
    }
    format!("\x1b[200~{body}{PASTE_END}").into_bytes()
}

/// A shared terminal paste is text input. Replace the controls that would
/// interrupt the foreground process, edit the line or close the bracket.
/// In bracketed mode the program receives the user's original line endings.
pub fn terminal_paste(text: &str, modes: &TermModes) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::with_capacity(text.len() + 12);
    if modes.bracketed_paste {
        result.extend_from_slice(b"\x1b[200~");
    }
    let mut bytes = text.bytes().peekable();
    while let Some(b) = bytes.next() {
        if !modes.bracketed_paste && b == b'\r' && bytes.peek() == Some(&b'\n') {
            bytes.next();
        }
        result.push(match b {
            b'\n' if !modes.bracketed_paste => b'\r',
            0 | 3..=5 | 8 | 15 | 17..=19 | 21..=23 | 26..=28 | 127 => b' ',
            _ => b,
        });
    }
    if modes.bracketed_paste {
        result.extend_from_slice(PASTE_END.as_bytes());
    }
    result
}

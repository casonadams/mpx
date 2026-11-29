//! Reads the host terminal's input through crossterm and translates it into `keys::Event`s.
use std::time::Instant;

use crossterm::event as host;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::keys::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

/// The screen size in cells, or 80x24 when the terminal does not say.
pub fn size() -> (u16, u16) {
    crossterm::terminal::size().unwrap_or((80, 24))
}

/// An input event and when the reader took it from the terminal, so the time it waited for the
/// event loop shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub event: Event,
    pub at: Instant,
}

/// Terminal input, read on its own thread and handed over a channel. crossterm's async
/// `EventStream` takes an internal lock on every poll while its reader thread holds it, so an
/// event loop selecting on it spins on that lock each time something else wakes it.
pub fn read_events() -> UnboundedReceiver<Received> {
    forward_events(host::read)
}

/// Calls `read` on a thread of its own and sends on what it returns as mpx events, until it fails
/// or the receiver is dropped.
pub fn forward_events(
    mut read: impl FnMut() -> std::io::Result<host::Event> + Send + 'static,
) -> UnboundedReceiver<Received> {
    let (tx, rx) = unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(event) = read() {
            let at = Instant::now();
            if let Some(event) = from_host(event)
                && tx.send(Received { event, at }).is_err()
            {
                break;
            }
        }
    });
    rx
}

/// The mpx event for a crossterm event; `None` for keys mpx has no use for (media, lock and lone
/// modifier keys).
pub fn from_host(event: host::Event) -> Option<Event> {
    Some(match event {
        host::Event::FocusGained => Event::FocusGained,
        host::Event::FocusLost => Event::FocusLost,
        host::Event::Key(key) => Event::Key(key_from_host(key)?),
        host::Event::Mouse(mouse) => Event::Mouse(mouse_from_host(mouse)),
        host::Event::Paste(text) => Event::Paste(text),
        host::Event::Resize(w, h) => Event::Resize(w, h),
    })
}

fn key_from_host(key: host::KeyEvent) -> Option<KeyEvent> {
    let kind = match key.kind {
        host::KeyEventKind::Press => KeyEventKind::Press,
        host::KeyEventKind::Repeat => KeyEventKind::Repeat,
        host::KeyEventKind::Release => KeyEventKind::Release,
    };
    Some(KeyEvent::new_with_kind(
        code_from_host(key.code)?,
        modifiers_from_host(key.modifiers),
        kind,
    ))
}

fn code_from_host(code: host::KeyCode) -> Option<KeyCode> {
    Some(match code {
        host::KeyCode::Char(c) => KeyCode::Char(c),
        host::KeyCode::Enter => KeyCode::Enter,
        host::KeyCode::Esc => KeyCode::Esc,
        host::KeyCode::Tab => KeyCode::Tab,
        host::KeyCode::BackTab => KeyCode::BackTab,
        host::KeyCode::Backspace => KeyCode::Backspace,
        host::KeyCode::Up => KeyCode::Up,
        host::KeyCode::Down => KeyCode::Down,
        host::KeyCode::Left => KeyCode::Left,
        host::KeyCode::Right => KeyCode::Right,
        host::KeyCode::Home => KeyCode::Home,
        host::KeyCode::End => KeyCode::End,
        host::KeyCode::PageUp => KeyCode::PageUp,
        host::KeyCode::PageDown => KeyCode::PageDown,
        host::KeyCode::Insert => KeyCode::Insert,
        host::KeyCode::Delete => KeyCode::Delete,
        host::KeyCode::F(n) => KeyCode::F(n),
        _ => return None,
    })
}

fn modifiers_from_host(mods: host::KeyModifiers) -> KeyModifiers {
    [
        (host::KeyModifiers::SHIFT, KeyModifiers::SHIFT),
        (host::KeyModifiers::CONTROL, KeyModifiers::CONTROL),
        (host::KeyModifiers::ALT, KeyModifiers::ALT),
        (host::KeyModifiers::SUPER, KeyModifiers::SUPER),
        (host::KeyModifiers::HYPER, KeyModifiers::HYPER),
        (host::KeyModifiers::META, KeyModifiers::META),
    ]
    .into_iter()
    .filter(|(theirs, _)| mods.contains(*theirs))
    .fold(KeyModifiers::NONE, |all, (_, ours)| all | ours)
}

fn mouse_from_host(mouse: host::MouseEvent) -> MouseEvent {
    let button = |b: host::MouseButton| match b {
        host::MouseButton::Left => MouseButton::Left,
        host::MouseButton::Right => MouseButton::Right,
        host::MouseButton::Middle => MouseButton::Middle,
    };
    let kind = match mouse.kind {
        host::MouseEventKind::Down(b) => MouseEventKind::Down(button(b)),
        host::MouseEventKind::Up(b) => MouseEventKind::Up(button(b)),
        host::MouseEventKind::Drag(b) => MouseEventKind::Drag(button(b)),
        host::MouseEventKind::Moved => MouseEventKind::Moved,
        host::MouseEventKind::ScrollDown => MouseEventKind::ScrollDown,
        host::MouseEventKind::ScrollUp => MouseEventKind::ScrollUp,
        host::MouseEventKind::ScrollLeft => MouseEventKind::ScrollLeft,
        host::MouseEventKind::ScrollRight => MouseEventKind::ScrollRight,
    };
    MouseEvent {
        kind,
        column: mouse.column,
        row: mouse.row,
        modifiers: modifiers_from_host(mouse.modifiers),
    }
}

//! Read the host terminal's input as `keys::Event` values.
use std::time::Instant;

use crossterm::event as host;
use tokio::sync::mpsc::{Receiver, channel};

use crate::keys::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

/// The screen size in cells, or 80x24 when the terminal does not say.
pub fn size() -> (u16, u16) {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        if let Some(size) = size_of(std::io::stdout().as_fd()) {
            return size;
        }
    }
    crossterm::terminal::size().unwrap_or((80, 24))
}

/// Query the actual display descriptor. Opening the controlling terminal
/// on every frame costs a file lookup and can give the wrong window for a
/// redirected process. Pipes and terminals with no size use the fallback.
#[cfg(unix)]
pub fn size_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<(u16, u16)> {
    window_of(fd).map(|s| (s.ws_col, s.ws_row))
}

/// The kernel may know a terminal's cell grid but not its pixel size
/// (for example inside another multiplexer). Never send zero metrics.
#[cfg(unix)]
pub fn cell_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<(u16, u16)> {
    let s = window_of(fd)?;
    let per = |pixels: u16, cells: u16| {
        ((u32::from(pixels) + u32::from(cells) / 2) / u32::from(cells)) as u16
    };
    let cell = (per(s.ws_xpixel, s.ws_col), per(s.ws_ypixel, s.ws_row));
    (cell.0 != 0 && cell.1 != 0).then_some(cell)
}

#[cfg(unix)]
fn window_of(fd: std::os::fd::BorrowedFd<'_>) -> Option<libc::winsize> {
    use std::os::fd::AsRawFd;
    let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
    // SAFETY: fd remains borrowed, and the kernel fills size on success.
    let size = unsafe {
        if libc::ioctl(fd.as_raw_fd(), libc::TIOCGWINSZ, size.as_mut_ptr()) != 0 {
            return None;
        }
        size.assume_init()
    };
    (size.ws_col > 0 && size.ws_row > 0).then_some(size)
}

/// An input event and when the reader took it from the terminal, so the time it waited for the
/// event loop shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub event: Event,
    pub at: Instant,
}

enum Source {
    Queued(Receiver<Received>),
    #[cfg(unix)]
    Local(Box<super::local::Local>),
}

/// Terminal input, with a run of queued mouse drags or resizes merged into the last one.
pub struct TerminalInput {
    source: Source,
    /// The event that ended the last merged run, handed out next.
    held: Option<Received>,
}

impl TerminalInput {
    pub fn new(rx: Receiver<Received>) -> Self {
        Self {
            source: Source::Queued(rx),
            held: None,
        }
    }

    #[cfg(unix)]
    pub(crate) fn available(&self) -> bool {
        self.held.is_none() && matches!(&self.source, Source::Local(reader) if reader.available())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) async fn lend_display(
        &mut self,
        socket: &tokio::net::UnixStream,
    ) -> std::io::Result<()> {
        match &mut self.source {
            Source::Local(reader) if reader.available() && self.held.is_none() => {
                reader.lend_display(socket).await
            }
            _ => Err(std::io::ErrorKind::NotConnected.into()),
        }
    }

    #[cfg(unix)]
    pub(in crate::tui) async fn lend(
        &mut self,
        client: &mut crate::client::Client,
        created_ms: u64,
        allowed: String,
        policy: crate::keys::KeyPolicy,
    ) -> std::io::Result<()> {
        match &mut self.source {
            Source::Local(reader) => reader.lend(client, created_ms, allowed, policy).await,
            Source::Queued(_) => Err(std::io::ErrorKind::NotConnected.into()),
        }
    }

    fn queued(&mut self) -> Option<Received> {
        match &mut self.source {
            Source::Queued(rx) => rx.try_recv().ok(),
            #[cfg(unix)]
            Source::Local(reader) => reader.pop(),
        }
    }

    /// Takes the held event, if any, without waiting: it then completes in the same poll, so
    /// `select!` never drops it. A merged run is stamped with when its first event was read.
    pub async fn recv(&mut self) -> Option<Received> {
        let first = match self.held.take() {
            Some(received) => received,
            None => match &mut self.source {
                Source::Queued(rx) => rx.recv().await?,
                #[cfg(unix)]
                Source::Local(reader) => reader.recv().await?,
            },
        };
        let mut last_at = first.at;
        let (event, next) = latest_of_run(first.event, || {
            self.queued().map(|received| {
                last_at = received.at;
                received.event
            })
        });
        self.held = next.map(|event| Received { event, at: last_at });
        Some(Received {
            event,
            at: first.at,
        })
    }
}

/// The last of a run of events already queued after `first` that only the latest of matters, and
/// the first queued event that is not part of the run, to handle next. A fast mouse drag sends many
/// motions, and dragging the terminal window's edge many sizes: only the latest position or size
/// is handled, so a burst costs one layout and one resize of each pane, not one per event.
pub fn latest_of_run(
    first: Event,
    mut queued: impl FnMut() -> Option<Event>,
) -> (Event, Option<Event>) {
    #[derive(PartialEq)]
    enum Run {
        Drag,
        Resize,
    }
    let run = |ev: &Event| match ev {
        Event::Mouse(m) if matches!(m.kind, MouseEventKind::Drag(_)) => Some(Run::Drag),
        Event::Resize(..) => Some(Run::Resize),
        _ => None,
    };
    let Some(kind) = run(&first) else {
        return (first, None);
    };
    let mut last = first;
    while let Some(next) = queued() {
        if run(&next).as_ref() != Some(&kind) {
            return (last, Some(next));
        }
        last = next;
    }
    (last, None)
}

/// Read a raw Unix terminal directly in the event loop. Other inputs
/// keep the crossterm reader on its own thread so polling never spins
/// on an internal crossterm lock while the reader is blocked.
pub fn read_events() -> TerminalInput {
    #[cfg(unix)]
    if tokio::runtime::Handle::try_current().is_ok()
        && let Some(path) = crate::clients::tty_path(libc::STDOUT_FILENO)
        && let Ok(reader) = super::local::Local::open(path.as_ref())
    {
        return TerminalInput {
            source: Source::Local(Box::new(reader)),
            held: None,
        };
    }
    forward_events(host::read)
}

/// Calls `read` on a thread of its own and sends on what it returns as mpx events, until it fails
/// or the receiver is dropped.
pub fn forward_events(
    mut read: impl FnMut() -> std::io::Result<host::Event> + Send + 'static,
) -> TerminalInput {
    // Keep the reader from outpacing a blocked local or remote client.
    let (tx, rx) = channel(512);
    std::thread::spawn(move || {
        while let Ok(event) = read() {
            let at = Instant::now();
            let Some(event) = from_host(event) else {
                continue;
            };
            match tx.try_send(Received { event, at }) {
                Ok(()) => (),
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => break,
                Err(tokio::sync::mpsc::error::TrySendError::Full(event)) => {
                    if tx.blocking_send(event).is_err() {
                        break;
                    }
                }
            }
        }
    });
    TerminalInput::new(rx)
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

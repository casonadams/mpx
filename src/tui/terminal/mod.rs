//! The host terminal the TUI runs in: raw mode and the modes it sets, the queries it answers at
//! attach, and its input. The only module that talks to crossterm.
#[cfg(unix)]
mod decode;
mod input;
#[cfg(unix)]
mod local;
#[cfg(unix)]
pub use decode::InputDecoder;
mod query;
#[cfg(unix)]
mod writer;

use crossterm::{
    cursor::{Hide, Show},
    event::{
        DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
        EnableMouseCapture,
    },
    queue,
    terminal::{
        Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
        enable_raw_mode,
    },
};
use std::io::{self, Write, stdout};

pub use input::{
    Received, TerminalInput, forward_events, from_host, latest_of_run, read_events, size,
};
#[cfg(unix)]
pub use input::{cell_of, size_of};
pub use query::{
    TerminalReport, attach_query, margins_reply, osc_color_reply, palette_reply, parse_color_spec,
    query_terminal, report_from,
};
#[cfg(unix)]
pub use writer::TerminalWriter;

/// Focus reporting on (DEC 1004) and off: sent only when `focus-events` asks for it.
const FOCUS_ON: &[u8] = b"\x1b[?1004h";
const FOCUS_OFF: &[u8] = b"\x1b[?1004l";
/// Kitty keyboard modes the client can consume. Only a local option can
/// change the host terminal's keyboard stack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Keyboard {
    #[default]
    Legacy,
    Disambiguate,
    Events,
}

impl Keyboard {
    fn push(self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Legacy => Ok(()),
            Self::Disambiguate => out.write_all(b"\x1b[>1u"),
            Self::Events => out.write_all(b"\x1b[>3u"),
        }
    }
}

const KEYBOARD_POP: &[u8] = b"\x1b[<u";

/// What the terminal is sent to show the TUI: the alternate screen, cleared, cursor hidden, mouse
/// and paste reporting on, autowrap off so the status bar never scrolls the screen.
pub fn enter_sequence() -> Vec<u8> {
    let mut out = Vec::new();
    let _ = queue!(
        out,
        EnterAlternateScreen,
        Clear(ClearType::All),
        Hide,
        EnableMouseCapture,
        EnableBracketedPaste
    );
    out.extend_from_slice(b"\x1b[?7l");
    out
}

/// What the terminal is sent to hand the screen back to the shell: the synchronized update ended,
/// autowrap on, focus, paste and mouse reporting off, the main screen and the cursor shown in the
/// terminal's default shape.
pub fn leave_sequence() -> Vec<u8> {
    let mut out = b"\x1b[?2026l\x1b[?7h\x1b[0 q".to_vec();
    let _ = queue!(
        out,
        DisableFocusChange,
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen,
        Show
    );
    out
}

/// The window title stack: the title the terminal had is saved before the TUI sets its own, and
/// restored on exit.
const TITLE_PUSH: &[u8] = b"\x1b[22;2t";
const TITLE_POP: &[u8] = b"\x1b[23;2t";

/// The terminal the TUI draws on. Focus reporting and the keyboard protocol are on while the
/// options ask for them, and only then: `sync` writes each change once.
pub struct TerminalGuard {
    focus: bool,
    keys: Keyboard,
    titled: bool,
    restore_stdout: bool,
}

impl TerminalGuard {
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut out = stdout();
        out.write_all(&enter_sequence())?;
        out.flush()?;
        Ok(Self {
            focus: false,
            keys: Keyboard::Legacy,
            titled: false,
            restore_stdout: true,
        })
    }

    /// Turns focus reporting and the keyboard protocol on or off to match `focus` and `keys`, writing
    /// only what changed.
    pub fn sync<W: Write>(&mut self, out: &mut W, focus: bool, keys: Keyboard) -> io::Result<()> {
        if focus != self.focus {
            self.focus = focus;
            out.write_all(if focus { FOCUS_ON } else { FOCUS_OFF })?;
        }
        if keys != self.keys {
            if self.keys != Keyboard::Legacy {
                out.write_all(KEYBOARD_POP)?;
                self.keys = Keyboard::Legacy;
            }
            keys.push(out)?;
            self.keys = keys;
        }
        Ok(())
    }

    /// Sets the outer terminal's title, saving the one it had on first use.
    pub fn set_title<W: Write>(&mut self, out: &mut W, title: &str) -> io::Result<()> {
        if !self.titled {
            self.titled = true;
            out.write_all(TITLE_PUSH)?;
        }
        write!(out, "\x1b]2;{title}\x1b\\")
    }

    pub(in crate::tui) fn defer_restore(&mut self) {
        self.restore_stdout = false;
    }

    pub(in crate::tui) fn leave_on(&self, out: &mut impl Write) -> io::Result<()> {
        if self.keys != Keyboard::Legacy {
            out.write_all(KEYBOARD_POP)?;
        }
        out.write_all(&leave_sequence())?;
        if self.titled {
            out.write_all(TITLE_POP)?;
        }
        out.flush()
    }

    /// Stops the process as Ctrl-Z does: the shell gets its screen and cooked mode back, and the
    /// TUI takes the terminal again once the shell continues the process (SIGCONT).
    pub fn suspend(&self) -> io::Result<()> {
        Self::suspend_with(self.focus, self.keys)
    }

    pub(in crate::tui) async fn suspend_background(&self) -> io::Result<()> {
        let (focus, keys) = (self.focus, self.keys);
        tokio::task::spawn_blocking(move || Self::suspend_with(focus, keys))
            .await
            .map_err(io::Error::other)?
    }

    fn suspend_with(focus: bool, keys: Keyboard) -> io::Result<()> {
        let mut out = stdout();
        if keys != Keyboard::Legacy {
            out.write_all(KEYBOARD_POP)?;
        }
        out.write_all(&leave_sequence())?;
        out.flush()?;
        disable_raw_mode()?;
        stop_process();
        enable_raw_mode()?;
        out.write_all(&enter_sequence())?;
        if focus {
            out.write_all(FOCUS_ON)?;
        }
        keys.push(&mut out)?;
        out.flush()
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.restore_stdout {
            let _ = self.leave_on(&mut stdout());
        }
        let _ = disable_raw_mode();
    }
}

/// Sends SIGTSTP to this process. Its default action stops the process, so the call returns once
/// the shell continues it.
#[cfg(unix)]
fn stop_process() {
    // SAFETY: getpid and kill take no pointers and touch no memory of this process.
    unsafe {
        libc::kill(libc::getpid(), libc::SIGTSTP);
    }
}

#[cfg(not(unix))]
fn stop_process() {}

/// Turns the terminal's mouse reporting on or off to match `want`; `captured` is what it is set to.
pub fn sync_mouse_capture<W: Write>(out: &mut W, want: bool, captured: &mut bool) {
    if want == *captured {
        return;
    }
    let _ = if want {
        queue!(out, EnableMouseCapture)
    } else {
        queue!(out, DisableMouseCapture)
    };
    let _ = out.flush();
    *captured = want;
}

/// The last pane write may be partial. Cancel any unfinished sequence or
/// synchronized update and reset scroll margins before the TUI repaints.
pub(crate) fn reset_display(out: &mut impl Write) -> io::Result<()> {
    out.write_all(b"\x18\x1b\\\x1b[?2026l\x1b[r\x1b[0m")?;
    out.flush()
}

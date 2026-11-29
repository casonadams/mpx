use tracing::Level;

use crate::session_log::SessionLog;

/// Appends every panic (thread, location, message, backtrace) to the session log. The TUI's
/// stderr is hidden behind the alternate screen, so without this a crash leaves nothing behind.
/// With `echo`, the previous hook also reports it on stderr; leave it off when stderr is the log
/// itself (a daemon mpx started), which would record it twice.
pub fn install_panic_log(log: SessionLog, echo: bool) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let report = format!(
            "thread '{}' {info}\n{}",
            thread.name().unwrap_or("<unnamed>"),
            std::backtrace::Backtrace::force_capture()
        );
        let _ = log.append(Level::ERROR, "mpx::panic", &report);
        if echo {
            previous(info);
        }
    }));
}

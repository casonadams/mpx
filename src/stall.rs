//! Steps slow enough for a user to notice, written to the session's log so a freeze that cannot
//! be caught live leaves a record of what was slow and for how long.
use std::fmt::{self, Debug, Write as _};
use std::io;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use tracing::Level;

use crate::session_log::SessionLog;

/// Steps at least this long are logged: well past a frame, short of what reads as a hang.
pub const SLOW_STEP: Duration = Duration::from_millis(250);

pub fn is_slow(took: Duration) -> bool {
    took >= SLOW_STEP
}

/// The log message for `what` having taken `took`.
pub fn slow_message(what: &str, took: Duration) -> String {
    format!("slow: {what} took {}ms", took.as_millis())
}

/// Logs `what` at warn level when it took `SLOW_STEP` or longer.
pub fn warn_if_slow(what: &str, took: Duration) {
    if is_slow(took) {
        tracing::warn!("{}", slow_message(what, took));
    }
}

/// Appends a line for `what` from `target` to `log` when it took `SLOW_STEP` or longer.
pub fn record_if_slow(
    log: &SessionLog,
    target: &str,
    what: &str,
    took: Duration,
) -> io::Result<()> {
    if !is_slow(took) {
        return Ok(());
    }
    log.append(Level::WARN, target, &slow_message(what, took))
}

/// The start of `value`'s `Debug` form, up to its first field: a variant path such as
/// `Node(Send`, without the data a request carries (typed keys, pasted text).
pub fn debug_head(value: &impl Debug) -> String {
    struct Head(String);
    impl fmt::Write for Head {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            match s.find([' ', '{', '"', '[', ',', ')']) {
                Some(end) => {
                    self.0.push_str(&s[..end]);
                    Err(fmt::Error)
                }
                None => {
                    self.0.push_str(s);
                    Ok(())
                }
            }
        }
    }
    let mut head = Head(String::new());
    let _ = write!(head, "{value:?}");
    head.0.trim_end_matches('(').to_string()
}

/// When a watchdog reports a step that is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchdogTimes {
    /// How long a step runs before it is first reported.
    pub first: Duration,
    /// How long after each report the step is reported again.
    pub every: Duration,
}

impl Default for WatchdogTimes {
    fn default() -> Self {
        Self {
            first: Duration::from_secs(2),
            every: Duration::from_secs(5),
        }
    }
}

/// Whether a step that has run for `running`, last reported when it had run `reported`, is due
/// for a report.
pub fn watchdog_report_due(
    times: WatchdogTimes,
    running: Duration,
    reported: Option<Duration>,
) -> bool {
    match reported {
        None => running >= times.first,
        Some(at) => running >= at + times.every,
    }
}

#[derive(Debug)]
struct Running {
    what: &'static str,
    since: Instant,
    reported: Option<Duration>,
}

/// Reports, from a thread of its own, a step of an event loop that is still running, so a freeze
/// is on record while it lasts, even when the process is killed before the step ends. The thread
/// ends with the watchdog.
#[derive(Debug)]
pub struct Watchdog {
    running: Arc<Mutex<Option<Running>>>,
}

/// How often the watchdog thread looks at the running step.
const WATCHDOG_POLL: Duration = Duration::from_millis(100);

impl Watchdog {
    /// Starts watching; reports go to `log` as lines from `target`.
    pub fn start(log: SessionLog, target: &'static str, times: WatchdogTimes) -> Self {
        let running = Arc::new(Mutex::new(None));
        let watched = Arc::downgrade(&running);
        std::thread::Builder::new()
            .name("mpx-watchdog".into())
            .spawn(move || watch(&watched, &log, target, times))
            .map(|_| ())
            .unwrap_or_else(|e| tracing::error!("the watchdog thread did not start: {e}"));
        Self { running }
    }

    /// `what` starts now.
    pub fn enter(&self, what: &'static str) {
        if let Ok(mut running) = self.running.lock() {
            *running = Some(Running {
                what,
                since: Instant::now(),
                reported: None,
            });
        }
    }

    /// The running step ended.
    pub fn leave(&self) {
        if let Ok(mut running) = self.running.lock() {
            *running = None;
        }
    }
}

fn watch(
    running: &Weak<Mutex<Option<Running>>>,
    log: &SessionLog,
    target: &str,
    times: WatchdogTimes,
) {
    loop {
        std::thread::sleep(WATCHDOG_POLL);
        let Some(running) = running.upgrade() else {
            return;
        };
        let due = running.lock().ok().and_then(|mut slot| {
            let step = slot.as_mut()?;
            let ran = step.since.elapsed();
            watchdog_report_due(times, ran, step.reported).then(|| {
                step.reported = Some(ran);
                (step.what, ran)
            })
        });
        if let Some((what, ran)) = due {
            let message = format!("stalled: still in {what} after {}ms", ran.as_millis());
            if log.append(Level::WARN, target, &message).is_err() {
                return;
            }
        }
    }
}

use std::time::Instant;

use tokio::sync::mpsc;

use super::pacing::TYPING_WINDOW;
use super::state::{App, AppOptions, AttachOpts, Flow, Mode, StreamRx};
use crate::client::Client;
use crate::protocol::{NewWindowOpts, SpawnOpts, StreamEvent};
use crate::tui::keymap;
use crate::tui::panes::resized_elsewhere;
use crate::tui::status::{local_utc_offset, restored_notice};
use crate::tui::stream::drop_superseded_lagged;

/// Stream events the app holds before its subscription stops reading the daemon. Small, so a pane
/// flooding faster than the app draws is paced by the daemon rather than queued here, ahead of a
/// keystroke's echo in another pane.
const STREAM_QUEUE: usize = 64;
/// Times output handling yields to let the rest of a burst arrive before its frame.
const BURST_YIELDS: usize = 4;

impl App {
    /// Attaches to the session: ensures a running window, subscribes to output and builds the app.
    pub async fn open(
        endpoint: &str,
        session: &str,
        opts: AppOptions,
    ) -> Result<(Self, StreamRx), String> {
        let keymap = keymap::resolve(&opts.config)?;
        let attach = opts.attach;
        let mut client = Client::connect(endpoint).await?;
        let sub_client = Client::connect(endpoint).await?;
        let started = ensure_running_window(&mut client).await;
        let (tx, rx) = mpsc::channel(STREAM_QUEUE);
        let mut app = Self::new(endpoint, session, client, keymap, tx, opts);
        app.report("new-window", started);
        app.subscribe_as(sub_client, attach);
        app.refresh_attached().await;
        app.apply_bindings().await;
        app.refresh_nodes().await;
        if let Ok(info) = app.client.info().await {
            // The daemon's name wins over the socket's: `rename-session` changes one, not the other.
            app.attachment.times = crate::format::SessionTimes {
                started_ms: info.created_ms,
                restored_ms: info.restored_ms,
            };
            app.session = info.name;
            if let Some(restored_ms) = info.restored_ms {
                app.say(restored_notice(restored_ms, local_utc_offset(restored_ms)));
            }
        }
        Ok((app, rx))
    }

    /// Replaces the event subscription with one bound to `client`'s session, as this client.
    pub fn subscribe(&mut self, client: Client) {
        self.subscribe_as(client, AttachOpts::default());
    }

    /// Replaces the event subscription with one bound to `client`'s session, registered as this
    /// client (with `exclusive`, the session's other clients are detached first, and with `hangup`
    /// their parents are hung up).
    pub(super) fn subscribe_as(&mut self, client: Client, attach: AttachOpts) {
        if let Some(task) = self.sub.task.take() {
            task.abort();
        }
        self.sub.generation += 1;
        let generation = self.sub.generation;
        let tx = self.sub.tx.clone();
        let terminal = self.attachment.terminal.clone();
        self.sub.task = Some(tokio::spawn(async move {
            let result = client
                .stream_as_client(
                    terminal,
                    attach.exclusive,
                    attach.hangup,
                    tx.clone(),
                    move |event| (generation, event),
                )
                .await;
            if result.is_err() {
                let _ = tx.send((generation, StreamEvent::Detached)).await;
            }
        }));
    }

    pub async fn refresh_nodes(&mut self) {
        if let Ok(nodes) = self.client.list().await {
            self.nodes = nodes;
        }
    }

    /// Applies stream events from the current subscription. The session ending is noticed when the
    /// next frame finds no panes in the layout.
    pub async fn on_stream(
        &mut self,
        first: Option<(u64, StreamEvent)>,
        rx: &mut StreamRx,
    ) -> Flow {
        self.on_stream_batch(collect_stream(first, rx).await).await
    }

    pub(super) async fn on_stream_batch(&mut self, mut batch: Vec<(u64, StreamEvent)>) -> Flow {
        if batch.is_empty() {
            return Flow::Continue;
        }
        batch.retain(|(generation, _)| *generation == self.sub.generation);
        let (runs, detached) = take_control_events(&mut batch);
        if detached {
            return Flow::Quit;
        }
        let echo = batch.iter().any(|(_, event)| {
            matches!(event, StreamEvent::Output { name, .. } if *name == self.active_pane)
        });
        // Output of panes nobody sees changes nothing on screen: no frame for it.
        let shown = batch.iter().any(|(_, event)| match event {
            StreamEvent::Output { name, .. } => self.keeps_screen(name),
            _ => true,
        });
        self.apply_batch(batch).await;
        for line in &runs {
            if self.run_forwarded(line).await == Flow::Quit {
                return Flow::Quit;
            }
        }
        if !shown && runs.is_empty() {
            return Flow::Continue;
        }
        let now = Instant::now();
        // The focused pane's output right after a keypress is likely its response: it goes out at
        // once, whatever other panes are flooding, for a few frames per keypress.
        let typing = echo
            && self.pacing.key_frames > 0
            && self
                .pacing
                .last_key
                .is_some_and(|at| now.saturating_duration_since(at) < TYPING_WINDOW);
        if typing {
            self.pacing.key_frames -= 1;
        }
        self.schedule_output_frame(now, typing);
        Flow::Continue
    }

    pub async fn on_tick(&mut self) -> Flow {
        self.layout.dirty = true;
        self.refresh_nodes().await;
        self.reclaim_resized_panes();
        self.refresh_attached().await;
        if matches!(self.mode, Mode::Overlay(_)) {
            self.refresh_overlay().await;
        }
        self.warm_scrollback();
        Flow::Continue
    }

    /// Shown panes whose terminal something else resized (`mpx resize-pane -x` on a lone pane, a
    /// client acting on an older layout) are sent this client's size for them again: their screen
    /// here has that size, so the program's output would not fit it. Every client lays a window
    /// out at the same size (`window-size`), so clients agree and do not take a pane back and forth.
    fn reclaim_resized_panes(&mut self) {
        let resized: Vec<String> = resized_elsewhere(&self.pane_dims, &self.nodes)
            .into_iter()
            .filter(|name| self.panes.iter().any(|(pane, ..)| pane == name))
            .collect();
        if resized.is_empty() {
            return;
        }
        for name in resized {
            self.pane_dims.remove(&name);
        }
        self.schedule_output_frame(Instant::now(), true);
    }

    /// Applies the events of the current subscription.
    async fn apply_batch(&mut self, mut batch: Vec<(u64, StreamEvent)>) {
        drop_superseded_lagged(&mut batch);
        for (generation, event) in batch {
            if generation != self.sub.generation {
                continue;
            }
            if self.apply_event(event).await {
                self.layout.dirty = true;
            }
        }
        self.after_input().await;
    }
}

pub(super) async fn collect_stream(
    first: Option<(u64, StreamEvent)>,
    rx: &mut StreamRx,
) -> Vec<(u64, StreamEvent)> {
    let Some(first) = first else {
        return Vec::new();
    };
    let mut batch = vec![first];
    drain_into(rx, &mut batch);
    // A pager page often arrives in several reads; yield to draw the burst in one frame.
    for _ in 0..BURST_YIELDS {
        tokio::task::yield_now().await;
        if !drain_into(rx, &mut batch) {
            break;
        }
    }
    batch
}

/// Creates a shell window when the session has no running pane.
async fn ensure_running_window(client: &mut Client) -> Result<(), String> {
    let has_running = client
        .list()
        .await
        .map(|nodes| nodes.iter().any(|n| n.is_running()))
        .unwrap_or(false);
    if has_running {
        return Ok(());
    }
    let cwd = std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let spawn = SpawnOpts {
        command: String::new(),
        pty: true,
        cwd,
        ..SpawnOpts::default()
    };
    client
        .new_window(NewWindowOpts {
            name: None,
            spawn,
            focus: true,
        })
        .await
        .map(|_| ())
}

/// Moves every event already queued into `batch`; returns whether there was any.
fn drain_into(rx: &mut StreamRx, batch: &mut Vec<(u64, StreamEvent)>) -> bool {
    let before = batch.len();
    while let Ok(more) = rx.try_recv() {
        batch.push(more);
    }
    batch.len() > before
}

/// Removes the run and detach events from `batch`: the lines to run, and whether the client was
/// detached.
fn take_control_events(batch: &mut Vec<(u64, StreamEvent)>) -> (Vec<String>, bool) {
    let mut runs = Vec::new();
    let mut detached = false;
    batch.retain(|(_, event)| match event {
        StreamEvent::Detached => {
            detached = true;
            false
        }
        StreamEvent::Run { line } => {
            runs.push(line.clone());
            false
        }
        _ => true,
    });
    (runs, detached)
}

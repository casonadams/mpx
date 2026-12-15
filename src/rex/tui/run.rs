mod display;
use super::{
    Action, App, Args, Choice, Command, Config, Error, Peer, Phase, Profiles, Prompt, Result,
};
use crate::{
    rex::{
        remote::Endpoint,
        workspace::{Connect, Edit, Frame, Launch, Links, Listing, Output, Sender, Update},
    },
    tui::{TerminalGuard, app::FramePacing, render::copy_to_clipboard, terminal},
};
use indexmap::IndexMap;
use std::{collections::HashMap, future::poll_fn, io::Write, sync::Arc, task::Poll, time::Instant};
use tokio::{
    sync::{Semaphore, mpsc},
    task::AbortHandle,
};

struct Task(AbortHandle);
impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort()
    }
}

struct Link {
    epoch: u64,
    sender: Sender,
    local: bool,
    _task: Task,
}

struct Check {
    epoch: u64,
    previous: Phase,
    _task: Task,
}

struct Stream {
    size: (u16, u16),
    cell: Option<(u16, u16)>,
    output: Option<Output>,
}

enum Mail {
    Live(String, u64, Update),
    Listed(u64, Box<Listing>),
}

impl Peer {
    fn endpoints(&self, local: &[Endpoint]) -> Result<Vec<Endpoint>> {
        if self.label == "Local" {
            return Ok(local.to_vec());
        }
        self.endpoints.iter().map(|s| Endpoint::parse(s)).collect()
    }
}

/// One bounded receiver per mounted pane. Removing a pane drops its
/// queue along with its subscription, including any unread old frames.
/// Rotate after a read so an always-ready pane can't starve its neighbors.
async fn output(
    streams: &mut IndexMap<String, Stream>,
    next: &mut usize,
) -> (String, Option<Result<Frame>>) {
    poll_fn(|cx| {
        let len = streams.len();
        for i in 0..len {
            let index = (*next + i) % len;
            let (id, stream) = streams.get_index_mut(index).unwrap();
            if let Some(rx) = &mut stream.output
                && let Poll::Ready(frame) = rx.poll_recv(cx)
            {
                if !matches!(frame, Some(Ok(_))) {
                    stream.output = None;
                }
                *next = (index + 1) % len;
                return Poll::Ready((id.clone(), frame));
            }
        }
        Poll::Pending
    })
    .await
}

pub struct Console {
    pub app: App,
    pacing: FramePacing,
    local: Vec<Endpoint>,
    links: HashMap<String, Link>,
    checks: HashMap<String, Check>,
    streams: IndexMap<String, Stream>,
    next_pane: usize,
    counter: u64,
    cell: Option<(u16, u16)>,
    tx: mpsc::Sender<Mail>,
    rx: mpsc::Receiver<Mail>,
    limit: Arc<Semaphore>,
    pending: Option<(String, String)>,
    autostart: bool,
    profile_path: std::path::PathBuf,
}

impl Console {
    pub fn new(app: App, local: Vec<Endpoint>, path: std::path::PathBuf) -> Self {
        let (tx, rx) = mpsc::channel(96);
        Self {
            app,
            pacing: Default::default(),
            local,
            links: HashMap::new(),
            checks: HashMap::new(),
            streams: IndexMap::new(),
            next_pane: 0,
            counter: 0,
            cell: None,
            tx,
            rx,
            limit: Arc::new(Semaphore::new(4)),
            pending: None,
            autostart: true,
            profile_path: path,
        }
    }

    /// Open the selected workspace without reading config or entering raw mode.
    pub fn launch(
        config: &Config,
        profiles: Profiles,
        launch: Launch,
        path: std::path::PathBuf,
        size: (u16, u16),
    ) -> Result<Self> {
        let (start, eps) = launch.resolve(&profiles, &launch.host)?;
        let mut app = App::new(config, profiles, size)?;
        if app.peer(&start).is_none() {
            app.peers.push(Peer {
                label: start.clone(),
                endpoints: eps.iter().map(Endpoint::uri).collect(),
                ..Default::default()
            })
        }
        app.current = start.clone();
        let mut console = Self::new(app, vec![launch.local], path);
        console.autostart = launch.autostart;
        console.app.index = console
            .app
            .choices()
            .iter()
            .position(|row| row.peer == start)
            .unwrap_or(0);
        console.connect_to(&start, false, launch.session, None)?;
        Ok(console)
    }

    pub fn connect(&mut self, label: &str, pinned: bool) -> Result<()> {
        self.connect_to(label, pinned, None, None)
    }

    fn connect_to(
        &mut self,
        label: &str,
        pinned: bool,
        preferred: Option<String>,
        create: Option<String>,
    ) -> Result<()> {
        let p = self
            .app
            .peers
            .iter_mut()
            .find(|p| p.label == label)
            .ok_or_else(|| Error::missing("host not found"))?;
        if p.phase == Phase::Connecting {
            return Ok(());
        }
        let endpoints = p.endpoints(&self.local)?;
        self.checks.remove(label);
        // A listing can show a replacement server at the same address.
        // Retrying the live workspace must use its last authenticated id.
        let selecting = self.pending.as_ref().is_some_and(|(peer, _)| peer == label);
        let identity = if !selecting && label == self.app.current {
            &self.app.board.identity
        } else {
            &p.board.identity
        };
        let local = matches!(endpoints.as_slice(), [Endpoint::Local(_)]);
        let mut connect =
            Connect::for_host(label, endpoints, pinned.then_some(identity), self.autostart);
        if !pinned {
            p.preferred = preferred;
            p.retry = None;
        }
        connect.preferred.clone_from(&p.preferred);
        if connect.preferred.is_some() && self.pending.is_none() && label == self.app.current {
            self.pending = Some((label.into(), String::new()));
        }
        if let Some((host, sid)) = &self.pending
            && host == label
            && !sid.is_empty()
            && let Some(pin) = &mut connect.pin
        {
            pin.session.clone_from(sid);
        }
        p.phase = Phase::Connecting;
        self.counter += 1;
        let epoch = self.counter;
        let peer = label.to_string();
        let tx = self.tx.clone();
        if label == self.app.current {
            self.app.held.clear();
            // Keep the last image while reconnecting, but never use its
            // keyboard or mouse modes to encode input for a new stream.
            for pane in self.app.panes.values_mut() {
                pane.stopped = true;
                pane.focus = Default::default();
            }
            self.streams.clear()
        }
        let (sender, mut events) = connect.start_with(Links::Decline, p.retry.clone(), create);
        let task = tokio::spawn(async move {
            while let Some(update) = events.recv().await {
                if tx
                    .send(Mail::Live(peer.clone(), epoch, update))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        self.links.insert(
            label.into(),
            Link {
                epoch,
                sender,
                local,
                _task: Task(task.abort_handle()),
            },
        );
        Ok(())
    }

    fn discover(&mut self) {
        for p in &mut self.app.peers {
            if let Some(link) = self.links.get(&p.label) {
                if p.phase == Phase::Online
                    && let Err(e) = link.sender.send(Command::Refresh)
                {
                    self.app.notice = format!("{} · {e}", p.label);
                }
                continue;
            }
            if self.checks.contains_key(&p.label) {
                continue;
            }
            let previous = std::mem::replace(&mut p.phase, Phase::Checking);
            self.counter += 1;
            let epoch = self.counter;
            let label = p.label.clone();
            let endpoints = p.endpoints(&self.local);
            let tx = self.tx.clone();
            let limit = self.limit.clone();
            let task = tokio::spawn(async move {
                let Ok(_permit) = limit.acquire_owned().await else {
                    return;
                };
                let listing = Listing::check(label, endpoints).await;
                let _ = tx.send(Mail::Listed(epoch, Box::new(listing))).await;
            });
            self.checks.insert(
                p.label.clone(),
                Check {
                    epoch,
                    previous,
                    _task: Task(task.abort_handle()),
                },
            );
        }
    }

    fn dismiss_picker(&mut self) {
        for peer in &mut self.app.peers {
            if let Some(check) = self.checks.remove(&peer.label) {
                peer.phase = check.previous;
            }
        }
        // A late handshake must not take over after Esc. An already
        // submitted command has no automatic undo or retry.
        if let Some((host, _)) = self.pending.take()
            && let Some(p) = self.app.peers.iter_mut().find(|p| p.label == host)
            && p.phase == Phase::Connecting
        {
            self.links.remove(&host);
            p.phase = Phase::Offline("connection cancelled".into());
        }
    }

    fn receive(&mut self, mail: Mail) -> Result<bool> {
        // Results can arrive in any order. Keep the highlighted host,
        // session and window stable when earlier groups grow or shrink.
        let before = (self.app.mode == super::Mode::Picker)
            .then(|| self.app.choices().get(self.app.index).cloned())
            .flatten();
        match mail {
            Mail::Live(host, epoch, event) => {
                if self.links.get(&host).is_none_or(|l| l.epoch != epoch) {
                    return Ok(false);
                }
                self.update(&host, event)?;
            }
            Mail::Listed(epoch, listing) => {
                let Listing { host, result } = *listing;
                if self
                    .checks
                    .get(&host)
                    .is_none_or(|check| check.epoch != epoch)
                {
                    return Ok(false);
                }
                self.checks.remove(&host);
                if let Some(p) = self.app.peers.iter_mut().find(|p| p.label == host) {
                    p.phase = match result {
                        Ok(board) => {
                            p.board = board;
                            Phase::Available
                        }
                        Err(e) => Phase::Offline(e),
                    };
                }
            }
        }
        if let Some(before) = before
            && self.app.mode == super::Mode::Picker
        {
            let choices = self.app.choices();
            self.app.index = choices
                .iter()
                .position(|row| {
                    row.peer == before.peer
                        && row.session == before.session
                        && row.window == before.window
                })
                .or_else(|| choices.iter().position(|row| row.peer == before.peer))
                .unwrap_or(0);
        } else if self.app.mode == super::Mode::Normal && !self.checks.is_empty() {
            self.dismiss_picker();
        }
        Ok(true)
    }

    fn sync_streams(&mut self) -> Result<()> {
        if !self.app.online() {
            self.streams.clear();
            return Ok(());
        }
        let Some(link) = self.links.get(&self.app.current) else {
            return Ok(());
        };
        let sid = &self.app.board.identity.session;
        self.streams.retain(|k, _| self.app.panes.contains_key(k));
        let selected = self.app.board.focused().map(|pane| &pane.item.id);
        for (id, p) in &mut self.app.panes {
            let active = self.app.host_active && selected == Some(id);
            if let Some(command) = p.focus_changed(sid, id, active) {
                link.sender.send(command)?;
            }
            let size = (p.rect.width.max(1), p.rect.height.max(1));
            if let Some(stream) = self.streams.get_mut(id) {
                if stream.size != size || stream.cell != self.cell {
                    link.sender
                        .size_with_cell(sid, id, size.0.into(), size.1.into(), self.cell)?;
                    stream.size = size;
                    stream.cell = self.cell;
                }
                continue;
            }
            let output = link.sender.watch(sid, id)?;
            link.sender
                .size_with_cell(sid, id, size.0.into(), size.1.into(), self.cell)?;
            self.streams.insert(
                id.clone(),
                Stream {
                    size,
                    cell: self.cell,
                    output: Some(output),
                },
            );
        }
        Ok(())
    }

    fn update(&mut self, label: &str, event: Update) -> Result<()> {
        match event {
            Update::State(board) => {
                let target = self.pending.as_ref().is_some_and(|(peer, sid)| {
                    peer == label
                        && if sid.is_empty() {
                            !board.identity.session.is_empty()
                                && self.app.peer(label).is_some_and(|p| {
                                    p.board.identity.session != board.identity.session
                                })
                        } else {
                            sid == &board.identity.session
                        }
                });
                if target {
                    self.pending = None;
                    self.leave_host(label);
                }
                let active = self.app.view(label, *board, target);
                if active {
                    self.sync_streams()?
                }
            }
            Update::Question(request) => self.app.present(label, request),
            Update::QuestionEnded => {
                if self.app.current == label {
                    self.app.close_question()
                }
            }
            Update::Open(request) => {
                request.respond(false);
                if self.app.current == label {
                    self.app.notice = "Link declined · select the desktop client with -C".into()
                }
            }
            Update::Warning(e) => {
                if self.pending.as_ref().is_some_and(|(host, _)| host == label) {
                    self.pending = None
                }
                self.app.notice = format!("{label} · {e}");
            }
            Update::Disconnected(e, retry) => {
                if let Some(p) = self.app.peers.iter_mut().find(|p| p.label == label) {
                    p.retry = retry;
                    p.phase = Phase::Offline(e.clone())
                }
                if self.app.current == label {
                    self.app.close_question();
                    self.streams.clear();
                    self.app.held.clear();
                    self.app.notice = format!("Disconnected · {e} · r reconnect, s sessions")
                }
                self.links.remove(label);
                if self.pending.as_ref().is_some_and(|(host, _)| host == label) {
                    self.pending = None
                }
            }
        }
        Ok(())
    }

    fn leave_host(&mut self, next: &str) {
        if self.app.current == next {
            return;
        }
        self.streams.clear();
        let sid = &self.app.board.identity.session;
        if !sid.is_empty()
            && let Some(link) = self.links.get(&self.app.current)
        {
            let _ = link.sender.send(Edit::ReleaseSize.command(sid));
        }
    }

    fn select(&mut self, row: Choice) -> Result<()> {
        let peer = self
            .app
            .peer(&row.peer)
            .ok_or_else(|| Error::missing("host removed"))?;
        if peer.phase == Phase::Connecting {
            return Ok(());
        }
        self.pending = None;
        if peer.phase != Phase::Online && (peer.phase != Phase::Available || row.session.is_some())
        {
            if let Some(id) = row.session {
                self.pending = Some((row.peer.clone(), id));
                return self.connect(&row.peer, true);
            } else if self.app.current == row.peer {
                // Explicitly reopening the host header permits a fresh
                // listing. It cannot select a replacement session.
                self.app.board = Default::default();
                self.app.clear_panes();
            }
            return self.connect(&row.peer, false);
        }
        let Some(sid) = row.session else {
            if peer.board.sessions.is_empty() {
                self.app.ask(Prompt::Create(row.peer), String::new());
            } else {
                self.app.index += 1
            }
            return Ok(());
        };
        if sid == peer.board.identity.session {
            let board = peer.board.clone();
            self.leave_host(&row.peer);
            self.app.view(&row.peer, board, true);
            if let Some(window) = row.window {
                self.links[&row.peer]
                    .sender
                    .send(Edit::FocusWindow(&window).command(&sid))?;
            }
            self.sync_streams()
        } else {
            self.links[&row.peer]
                .sender
                .send(Command::Select(sid.clone()))?;
            self.pending = Some((row.peer, sid));
            Ok(())
        }
    }

    fn profiles(&mut self, profiles: Profiles, previous: Option<&str>) {
        if let Some(label) = previous {
            if self.pending.as_ref().is_some_and(|(host, _)| host == label) {
                self.pending = None;
            }
            self.checks.remove(label);
            self.links.remove(label);
            self.app.peers.retain(|p| p.label != label);
            if self.app.current == label {
                self.streams.clear();
                self.app.unselect();
            }
        }
        for profile in profiles.hosts {
            if self.app.peer(&profile.label).is_none() {
                self.app.peers.push(Peer {
                    label: profile.label,
                    endpoints: profile.endpoints,
                    saved: true,
                    ..Default::default()
                })
            }
        }
    }

    pub fn dispatch(&mut self, action: Action) -> Result<bool> {
        match action {
            Action::Quit => return Ok(false),
            Action::None => (),
            Action::Discover => self.discover(),
            Action::Reconnect(label) => self.connect(&label, true)?,
            Action::Select(row) => self.select(row)?,
            Action::Save(old, p) => {
                let list = Profiles::change(&self.profile_path, |profiles| {
                    profiles.save(old.as_deref(), p)
                })?;
                self.profiles(list, old.as_deref());
            }
            Action::Forget(label) => {
                let list =
                    Profiles::change(&self.profile_path, |profiles| profiles.remove(&label))?;
                self.profiles(list, Some(&label));
            }
            Action::Send(label, command) => {
                if let Some(link) = self.links.get(&label) {
                    let new = matches!(command, Command::New(_));
                    link.sender.send(command)?;
                    if new {
                        self.pending = Some((label, String::new()))
                    }
                } else if let Command::New(name) = command
                    && self
                        .app
                        .peer(&label)
                        .is_some_and(|p| p.phase == Phase::Available)
                {
                    self.pending = Some((label.clone(), String::new()));
                    self.connect_to(&label, true, None, Some(name))?;
                }
            }
            Action::Write(id, data) => {
                if self.app.online()
                    && !data.is_empty()
                    && let Some(link) = self.links.get(&self.app.current)
                {
                    link.sender
                        .input(&self.app.board.identity.session, &id, &data)?
                }
            }
            Action::Yank(line) => copy_to_clipboard(&line),
        }
        Ok(true)
    }

    pub async fn next(&mut self) -> Result<bool> {
        let (id, frame) = tokio::select! {
            Some(mail) = self.rx.recv() => return self.receive(mail),
            frame = output(&mut self.streams, &mut self.next_pane) => frame,
        };
        if let Some(Ok(data)) = frame {
            let focused = self
                .app
                .board
                .focused()
                .is_some_and(|pane| pane.item.id == id);
            self.app.apply(&id, data);
            // DEC 1004 can be enabled after the initial snapshot.
            if let Some(p) = self.app.panes.get_mut(&id)
                && let Some(command) = p.focus_changed(
                    &self.app.board.identity.session,
                    &id,
                    focused && self.app.host_active,
                )
                && let Some(link) = self.links.get(&self.app.current)
            {
                link.sender.send(command)?;
            }
            self.pacing.pane_output(Instant::now(), focused)
        } else if let Some(p) = self.app.panes.get_mut(&id) {
            p.stopped = true;
            if self
                .app
                .board
                .focused()
                .is_some_and(|pane| pane.item.id == id)
            {
                self.app.held.clear();
            }
            let reason = frame
                .and_then(Result::err)
                .map(|e| e.to_string())
                .unwrap_or_else(|| "Stream ended".into());
            self.app.notice = format!("{reason}. Use the prefix then r to reconnect.");
            return Ok(true);
        }
        Ok(false)
    }

    pub fn input(&mut self, event: crate::keys::Event) -> Result<bool> {
        let resize = matches!(event, crate::keys::Event::Resize(..));
        let typing = matches!(
            event,
            crate::keys::Event::Key(_) | crate::keys::Event::Paste(_)
        ) && self.app.mode == super::Mode::Normal
            && self.app.notice.is_empty();
        let picking = self.app.mode == super::Mode::Picker;
        let action = self.app.event(event);
        self.pacing.forwarded = typing && matches!(action, Action::Write(..));
        if self.pacing.forwarded {
            self.pacing.key_pressed(Instant::now());
        }
        if resize {
            self.sync_streams()?
        }
        let keep = self.dispatch(action)?;
        if picking && self.app.mode == super::Mode::Normal {
            self.dismiss_picker();
        }
        Ok(keep)
    }
}

pub async fn run(a: &Args) -> Result<i32> {
    let path = Profiles::path();
    let mut profiles = Profiles::read(&path)?;
    let launch = Launch::from_args(a, &mut profiles)?;
    // Poll the console on the same task queue as the control and pane
    // workers. Waiting in block_on costs extra wakeups under heavy output.
    let task = tokio::spawn(run_console(launch, profiles, path));
    let _cancel = Task(task.abort_handle());
    task.await.map_err(|e| Error::internal(e.to_string()))?
}

async fn run_console(launch: Launch, profiles: Profiles, path: std::path::PathBuf) -> Result<i32> {
    let config = Config::load()?;
    let mut console = Console::launch(&config, profiles, launch, path, terminal::size())?;
    let mut guard = TerminalGuard::enter()?;
    let mut stdout = std::io::stdout();
    let keyboard = match config.terminal.extended_keys {
        crate::config::ExtendedKeys::Off => terminal::Keyboard::Legacy,
        _ => terminal::Keyboard::Events,
    };
    guard.sync(&mut stdout, config.terminal.focus_events, keyboard)?;
    stdout.flush()?;
    let mut input = terminal::read_events();
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        console.cell = terminal::cell_of(stdout.as_fd());
    }
    let mut display = display::Display::default();
    let render =
        crate::tui::app::daemon_render_enabled(std::env::var_os("MPX_DAEMON_RENDER").as_deref());
    let mut dirty = true;
    let mut stop = std::pin::pin!(tokio::signal::ctrl_c());
    loop {
        if dirty && display.active() {
            display.release(&mut console.app, &mut stdout).await?;
        }
        let active = display.active();
        if dirty
            || console
                .pacing
                .frame_due
                .is_some_and(|at| Instant::now() >= at)
        {
            if !active {
                stdout.write_all(&console.app.frame()?)?;
                stdout.flush()?;
            }
            console.pacing.drew(Instant::now());
        }
        let deadline = console.app.shortcut.deadline().map(Into::into);
        let draw = console.pacing.frame_due.map(Into::into);
        let local = render
            && console
                .links
                .get(&console.app.current)
                .is_some_and(|link| link.local);
        tokio::select! {
            _ = &mut stop => break,
            closed = display.wait(local) => {
                dirty = closed;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if !closed {
                    display.check(&console, &mut input).await;
                }
            }
            _ = crate::node::sleep_until_opt(deadline) => {
                console.app.shortcut = Default::default();
                dirty = true;
            }
            received = input.recv() => {
                let Some(event) = received else { break };
                display.changed();
                display.release(&mut console.app,&mut stdout).await?;
                #[cfg(unix)]
                if matches!(event.event,crate::keys::Event::Resize(..)){
                    use std::os::fd::AsFd;
                    console.cell=terminal::cell_of(stdout.as_fd());
                }
                match console.input(event.event) {
                    Ok(false) => break,
                    Ok(true) => dirty = active || !console.pacing.forwarded,
                    Err(e) => {
                        console.app.notice = e.to_string();
                        dirty = true;
                    }
                }
            }
            event = console.next() => {
                dirty = event.unwrap_or_else(|e| {
                    console.app.notice = e.to_string();
                    true
                });
                if dirty || !active {
                    display.changed();
                }
            }
            _ = crate::node::sleep_until_opt(draw) => dirty = !active,
        }
    }
    display.release(&mut console.app, &mut stdout).await?;
    drop(guard);
    console.streams.clear();
    futures_util::future::join_all(
        console
            .links
            .iter()
            .filter(|(name, _)| {
                console
                    .app
                    .peer(name)
                    .is_some_and(|p| p.phase == Phase::Online)
            })
            .map(|(_, link)| link.sender.detach()),
    )
    .await;
    Ok(0)
}

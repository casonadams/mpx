use crate::{AppOptions, font::Font};
use mpx::rex::{
    Error,
    hosts::Profiles,
    remote::Reconnect,
    workspace::{
        Board, Command, Connect, Dialog, Edit, Form, Identity, KeyState, Launch, Listing, OpenLink,
        Question, Sender, Update,
    },
};
use nsh_core::prelude::*;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    None,
    Palette,
    ThemePicker,
    Activity,
    Jump,
    Switch,
    OnHost,
    Sessions,
    Find,
    CopyMode,
    Links,
    QuickLook,
    Preview,
    Link,
    Directory,
    Insert,
    Upload,
    Diagnostics,
    Question,
    Ask(Dialog),
    Organize(mpx::rex::workspace::LayoutAction),
    AddHost,
    EditHost,
    ForgetHost,
    Font,
    Settings(crate::theme::Page),
    Phone,
}

pub(crate) enum UploadSource {
    Drop(Vec<String>),
    Clipboard(String),
}

enum Destination {
    Open(Option<String>),
    Retry,
    Selected(Identity),
    TearOff(crate::tray::TearOff),
    Create,
}

struct PendingConnection {
    sender: Sender,
    events: tokio::sync::mpsc::Receiver<Update>,
    create: bool,
    transfer: Option<Box<mpx::rex::workspace::LayoutSelection>>,
}

type Connector =
    Box<dyn Fn(Connect, Option<Reconnect>) -> (Sender, tokio::sync::mpsc::Receiver<Update>)>;

#[derive(Clone, Copy)]
pub struct Ui {
    pub quick: bool,
    pub app: Option<crate::tray::App>,
    pub root: Owner,
    pub board: Signal<Board>,
    pub shortcut: Signal<KeyState>,
    pub overrides: Signal<crate::commands::Overrides>,
    pub recording: Signal<Option<&'static str>>,
    pub sender: Signal<Option<Sender>>,
    pub generation: Signal<u64>,
    attempt: Signal<u64>,
    opening: Stored<Option<Spawned<()>>>,
    preferred: Stored<Option<String>>,
    retry: Stored<Option<Reconnect>>,
    pub host: Signal<String>,
    pub pending: Signal<String>,
    pub profiles: Signal<Profiles>,
    pub options: Stored<AppOptions>,
    connector: Stored<Connector>,
    launch: Signal<Option<Launch>>,
    pub error: Signal<String>,
    pub dismissed_notice: Signal<Option<std::time::Instant>>,
    pub panel: Signal<Panel>,
    pub native_save: Signal<bool>,
    settings_parent: Stored<Option<crate::theme::Page>>,
    pub settings_filter: Signal<String>,
    pub import_theme: Stored<bool>,
    pub link: Stored<Option<OpenLink>>,
    pub question: Stored<Option<Question>>,
    pub focused_terminal: Stored<Option<crate::panes::Focused>>,
    pub pane_colors: Signal<crate::theme::PaneColors>,
    pub history: Stored<String>,
    pub last_search: Stored<crate::review::Saved>,
    pub form: Stored<Option<Form>>,
    pub layout_selection: Stored<Option<mpx::rex::workspace::LayoutSelection>>,
    pub(crate) upload_source: Stored<Option<UploadSource>>,
    pub recent_paths: Stored<crate::dialogs::RecentPaths>,
    review_target: Stored<(u64, Option<String>)>,
    pub draft: Signal<String>,
    pub address: Signal<String>,
    pub editing: Signal<String>,
    pub sidebar: Signal<bool>,
    pub peek_header: Signal<u64>,
    pub peek_toolbar: Signal<u64>,
    pub sidebar_filter: Signal<String>,
    pub filtering: Signal<bool>,
    pub navigation: Stored<crate::navigation::Navigation>,
    pub marks: Signal<crate::navigation::Marks>,
    pub tab_titles: Signal<std::collections::BTreeMap<String, (String, String)>>,
    pub local_mouse: Signal<bool>,
    pub startup: Signal<crate::startup::Defaults>,
    pub settings: Signal<crate::theme::Settings>,
    pub themes: Signal<crate::theme::Library>,
    balance: Stored<crate::balance::History>,
    pub font: Signal<Font>,
    pub surface_size: Signal<(f32, f32)>,
    pub dimensions: Signal<(u32, u32)>,
}

pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("mpx-control")
            .enable_all()
            .build()
            .expect("start client workers")
    })
}

/// Shared only by workspaces in the same app. In particular, a change
/// to the font in one window must not be overwritten by stale preferences
/// when a second window changes the size.
#[derive(Clone, Copy)]
pub(crate) struct Device {
    startup: Signal<crate::startup::Defaults>,
    recent_paths: Stored<crate::dialogs::RecentPaths>,
    profiles: Signal<Profiles>,
    overrides: Signal<crate::commands::Overrides>,
    settings: Signal<crate::theme::Settings>,
    themes: Signal<crate::theme::Library>,
    font: Signal<Font>,
}

struct SavedSettings {
    startup: crate::startup::Defaults,
    font: Font,
    settings: crate::theme::Settings,
    themes: crate::theme::Library,
    overrides: crate::commands::Overrides,
}

impl SavedSettings {
    fn read(options: &AppOptions) -> Self {
        let path = &options.font_path;
        Self {
            font: Font::read(path),
            startup: crate::startup::Defaults::read(path),
            settings: crate::theme::Settings::read(&path.with_file_name("appearance.json")),
            themes: crate::theme::Library::load(&path.with_file_name("themes.json")),
            overrides: crate::commands::Overrides::load(&path.with_file_name("shortcuts.json")),
        }
    }
}

impl Device {
    pub(crate) fn load(options: &AppOptions) -> (Self, String) {
        let saved = Profiles::read(&options.profile_path);
        let prefs = SavedSettings::read(options);
        let error = saved
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        let device = Self {
            recent_paths: stored(Default::default()),
            profiles: signal(saved.unwrap_or_default()),
            overrides: signal(prefs.overrides),
            settings: signal(prefs.settings),
            themes: signal(prefs.themes),
            font: signal(prefs.font),
            startup: signal(prefs.startup),
        };
        crate::theme::watch(device.settings, device.themes);
        (device, error)
    }
}

impl Ui {
    pub fn reload_settings(self) -> Result<(), String> {
        let prefs = self.options.with(|options| SavedSettings::read(options));
        if let Some(app) = self.app {
            let quick = app.saved_quick_key();
            if !quick.is_empty() {
                prefs
                    .overrides
                    .global_key(&quick)
                    .map_err(|message| format!("Quick Terminal shortcut conflict. {message}"))?;
            }
        }
        if !prefs.settings.terminal.recent_paths {
            self.recent_paths.replace(Default::default());
        }
        if self.settings.with_untracked(|s| s.interface.layout) != prefs.settings.interface.layout {
            self.sidebar.set(true);
        }
        self.font.set(prefs.font);
        self.startup.set(prefs.startup);
        self.overrides.set(prefs.overrides);
        self.themes.set(prefs.themes);
        self.settings.set(prefs.settings);
        Ok(())
    }

    pub fn new(options: AppOptions, connect: Connector) -> Self {
        let app = use_context::<crate::tray::App>();
        let (device, error) = match app {
            Some(app) => app.device(&options),
            None => Device::load(&options),
        };
        let quick = crate::tray::is_quick();
        Self {
            app,
            root: Owner::current(),
            overrides: device.overrides,
            recording: signal(None),
            board: signal(Board::default()),
            shortcut: signal(KeyState::default()),
            sender: signal_with(None, SignalEquals::Never),
            generation: signal(0),
            attempt: signal(0),
            opening: stored(None),
            preferred: stored(None),
            retry: stored(None),
            host: signal("Local".to_string()),
            pending: signal(String::new()),
            profiles: device.profiles,
            options: stored(options),
            connector: stored(connect),
            launch: signal(None),
            error: signal(error),
            dismissed_notice: signal(None),
            panel: signal(Panel::None),
            native_save: signal(false),
            settings_parent: stored(None),
            settings_filter: signal(String::new()),
            import_theme: stored(false),
            link: stored(None),
            question: stored(None),
            focused_terminal: stored(None),
            pane_colors: signal(Default::default()),
            history: stored(String::new()),
            last_search: stored(Default::default()),
            form: stored(None),
            layout_selection: stored(None),
            upload_source: stored(None),
            recent_paths: device.recent_paths,
            startup: device.startup,
            review_target: stored((0, None)),
            draft: signal(String::new()),
            address: signal(String::new()),
            editing: signal(String::new()),
            quick,
            sidebar: signal(!quick),
            peek_header: signal(0),
            peek_toolbar: signal(0),
            sidebar_filter: signal(String::new()),
            filtering: signal(false),
            navigation: stored(Default::default()),
            marks: signal(Default::default()),
            tab_titles: signal(Default::default()),
            local_mouse: signal(false),
            settings: device.settings,
            themes: device.themes,
            balance: stored(crate::balance::History::default()),
            font: device.font,
            surface_size: signal((0., 0.)),
            dimensions: signal((0, 0)),
        }
    }

    pub fn start(self, launch: impl FnOnce(&mut Profiles) -> Result<Launch, Error>) {
        nsh_core::element::desktop::on_app_quit(move || {
            let sender = self.sender.get_untracked();
            async move {
                if let Some(sender) = sender {
                    let _ = runtime().spawn(async move { sender.detach().await }).await;
                }
            }
        });
        let mut profiles = self.profiles.get_untracked();
        match launch(&mut profiles) {
            Ok(mut launch) => {
                if crate::tray::is_quick()
                    && let Some(app) = self.app
                {
                    launch.host = app.quick_host();
                    launch.session = None;
                }
                let host = launch.host.clone();
                let session = launch.session.clone();
                self.profiles.set(profiles);
                self.launch.set(Some(launch));
                if let Some(transfer) = use_context::<crate::tray::TearOff>() {
                    self.connect_to(transfer.host.clone(), Destination::TearOff(transfer))
                } else {
                    self.connect_to(host, Destination::Open(session))
                }
            }
            Err(e) => self.error.set(e.to_string()),
        }
    }

    pub fn connect(self, label: String, resume: bool) {
        if label.is_empty() {
            self.open(Panel::Sessions);
            return;
        }
        self.connect_to(
            label,
            if resume {
                Destination::Retry
            } else {
                Destination::Open(None)
            },
        );
    }

    pub fn discover(self) -> Option<tokio::sync::mpsc::Receiver<Listing>> {
        let launch = self.launch.get_untracked()?;
        let active = self
            .sender
            .with_untracked(Option::is_some)
            .then(|| (self.host.get_untracked(), self.board.get_untracked()));
        let _guard = runtime().enter();
        let profiles = self.profiles.get_untracked();
        Some(match self.startup.with_untracked(|s| s.agent.clone()) {
            Some(agent) => launch.discover_with_agent(profiles, active, Some(agent)),
            None => launch.discover(profiles, active),
        })
    }

    pub fn new_on(self, host: String) {
        self.cancel_connection();
        if self.connected() && host == self.host.get_untracked() {
            self.open(Panel::Ask(Dialog::NewSession))
        } else {
            self.connect_to(host, Destination::Create);
        }
    }

    pub fn join(self, host: String, pin: Identity) {
        self.cancel_connection();
        if self.sender.with_untracked(Option::is_some)
            && self.host.get_untracked() == host
            && self.board.with_untracked(|b| b.identity.same_server(&pin))
        {
            if !pin.session.is_empty() && self.session() != pin.session {
                self.select(pin.session)
            }
            return;
        }
        self.connect_to(host, Destination::Selected(pin));
    }

    pub fn cancel_connection(self) {
        if let Some(task) = self.opening.replace(None) {
            // Dropping the pending update receiver cancels its SSH
            // handshake immediately. Keep the live workspace intact.
            task.cancel();
            self.pending.set(String::new());
        }
    }

    fn connect_to(self, label: String, target: Destination) {
        let Some(launch) = self.launch.get_untracked() else {
            return;
        };
        self.cancel_connection();
        let resume = matches!(target, Destination::Retry);
        let create = matches!(target, Destination::Create);
        let pin = match &target {
            Destination::Open(_) | Destination::Create => None,
            Destination::Retry => Some(self.board.with_untracked(|b| b.identity.clone())),
            Destination::Selected(id) => Some(id.clone()),
            Destination::TearOff(transfer) => Some(transfer.pin.clone()),
        };
        let transfer = match &target {
            Destination::TearOff(transfer) => Some(transfer.selection.clone()),
            _ => None,
        };
        if self.generation.get_untracked() == 0 && !resume {
            // A failed launch must retry the original host and session.
            self.host.set(label.clone());
            self.preferred.replace(match target {
                Destination::Open(preferred) => preferred,
                _ => None,
            });
            self.board
                .update(|b| b.identity = pin.clone().unwrap_or_default());
        }
        let (label, mut endpoints) =
            match self.profiles.with_untracked(|p| launch.resolve(p, &label)) {
                Ok(route) => route,
                Err(e) => {
                    self.error.set(e.to_string());
                    return;
                }
            };
        self.startup.with_untracked(|settings| {
            if let Some(agent) = &settings.agent {
                agent.apply(&mut endpoints);
            }
        });
        let next = self.attempt.get_untracked() + 1;
        self.attempt.set(next);
        self.pending.set(label.clone());
        let _guard = runtime().enter();
        let mut connect = Connect::for_host(&label, endpoints, pin.as_ref(), launch.autostart);
        connect.preferred = self.preferred.get();
        let (link, events) = self
            .connector
            .with(|start| start(connect, if resume { self.retry.get() } else { None }));
        self.root.run(move || {
            let task = spawn(self.listen(
                label,
                next,
                PendingConnection {
                    sender: link,
                    events,
                    create,
                    transfer,
                },
            ));
            self.opening.replace(Some(task));
        });
    }

    // A switch only replaces the active connection on the first validated
    // view. An old stream may still deliver events while its successor opens.
    async fn listen(self, label: String, id: u64, connection: PendingConnection) {
        let PendingConnection {
            sender,
            mut events,
            create,
            mut transfer,
        } = connection;
        let mut opening = Some(sender);
        while let Some(update) = events.recv().await {
            let current = if opening.is_some() {
                self.attempt
            } else {
                self.generation
            };
            if current.get_untracked() != id {
                break;
            }
            match update {
                Update::State(board) => {
                    let first = opening.is_some();
                    if let Some(sender) = opening.take() {
                        self.activate(&label, id, sender);
                    }
                    self.show_board(*board);
                    if let Some(selection) = transfer.take() {
                        self.try_send(|tx| {
                            tx.send(Command::Layout {
                                selection,
                                destination: String::new(),
                                undo: Default::default(),
                            })
                        });
                    }
                    if first && create {
                        self.open(Panel::Ask(Dialog::NewSession));
                    }
                }
                Update::Disconnected(reason, retry) => {
                    if self.attempt.get_untracked() == id {
                        self.opening.replace(None);
                        self.pending.set(String::new());
                    }
                    if opening.is_none() {
                        self.retry.replace(retry);
                        self.dismiss();
                        self.sender.set(None);
                    }
                    self.error.set(format!("{label} · {reason}"));
                    break;
                }
                Update::Warning(reason) => {
                    self.navigation.with(|h| h.cancel());
                    self.error.set(reason);
                }
                Update::Question(q) => self.ask(q),
                Update::QuestionEnded => self.end_question(),
                Update::Open(request) => self.request_link(request),
            }
        }
    }

    fn activate(self, label: &str, id: u64, sender: Sender) {
        self.navigation.with(|h| h.cancel());
        self.opening.replace(None);
        self.preferred.replace(None);
        self.retry.replace(None);
        self.dismiss();
        self.error.set(String::new());
        self.pending.set(String::new());
        self.host.set(label.to_owned());
        sender.set_split_balance(self.settings.with_untracked(|s| s.auto_balance));
        self.sender.set(Some(sender));
        self.generation.set(id);
    }

    fn show_board(self, board: Board) {
        if self.settings.with_untracked(|s| s.auto_balance) {
            let edits = self
                .board
                .with_untracked(|prev| self.balance.with(|h| h.update(prev, &board)));
            for edit in edits {
                self.try_send(|s| s.send(edit.command(&board.identity.session)));
            }
        } else {
            self.balance.replace(Default::default());
        }
        if !self
            .board
            .with_untracked(|prev| prev.same_key_target(&board))
        {
            if matches!(
                self.panel.get_untracked(),
                Panel::Links
                    | Panel::QuickLook
                    | Panel::Preview
                    | Panel::Find
                    | Panel::CopyMode
                    | Panel::Link
                    | Panel::Insert
                    | Panel::Upload
                    | Panel::Directory
            ) {
                self.dismiss();
            }
            self.shortcut.set(KeyState::default());
            self.last_search.replace(Default::default());
        }
        self.board.with_untracked(|old| {
            // Keep live divider drags, output and host switches immediate.
            if old.identity == board.identity
                && old.active == board.active
                && !old.panes.is_empty()
                && !board.panes.is_empty()
                && (old.zoomed != board.zoomed || old.panes.len() != board.panes.len())
            {
                self.animate_workspace();
            }
            self.marks.update(|m| m.observe(old, &board));
            if old.identity != board.identity {
                self.tab_titles.set(Default::default());
            } else if old.windows != board.windows {
                self.tab_titles.update(|titles| {
                    titles.retain(|id, _| board.windows.iter().any(|w| &w.id == id))
                });
            }
        });
        let jump = self
            .board
            .with_untracked(|old| self.navigation.with(|h| h.arrival(old, &board)));
        let focus = self.navigation.with(|h| h.observe(&board));
        self.board.set(board);
        if let Some(target) = jump {
            self.arrive(target);
        } else if let Some(block) = focus {
            self.submit(Edit::FocusPane(&block));
        }
    }

    fn can_prompt(self) -> bool {
        self.panel.get_untracked() == Panel::None && self.pending.get_untracked().is_empty()
    }

    fn ask(self, question: Question) {
        if self.can_prompt() && question.active() {
            self.question.replace(Some(question));
            self.open(Panel::Question);
        }
    }

    fn end_question(self) {
        if self.panel.get_untracked() == Panel::Question
            && self
                .question
                .with(|q| q.as_ref().is_some_and(|q| !q.active()))
        {
            self.question.replace(None);
            self.panel.set(Panel::None);
        }
    }

    fn request_link(self, request: OpenLink) {
        if self.can_prompt() && request.active() {
            self.link.replace(Some(request));
            self.open(Panel::Link);
            set_timeout(std::time::Duration::from_secs(9), move || {
                if self.link.with(|p| p.as_ref().is_some_and(|r| !r.active())) {
                    self.decline_link();
                }
            });
        }
    }

    pub fn connected(self) -> bool {
        self.sender.with(Option::is_some)
    }

    pub fn verified_local(self) -> bool {
        self.host.with_untracked(|host| host == "Local")
            && self.launch.with_untracked(|launch| {
                launch.as_ref().is_some_and(|launch| {
                    self.board
                        .with_untracked(|b| b.local_listener.as_ref() == Some(&launch.local))
                })
            })
    }

    pub fn try_send(self, send: impl FnOnce(&Sender) -> Result<(), Error>) {
        let Some(tx) = self.sender.get_untracked() else {
            self.error
                .set("Disconnected. Reconnect to send input.".into());
            return;
        };
        if let Err(e) = send(&tx) {
            self.error.set(e.to_string())
        }
    }

    pub fn session(self) -> String {
        self.board.with_untracked(|b| b.identity.session.clone())
    }
    pub fn block(self) -> Option<String> {
        self.board
            .with_untracked(|b| b.focused().map(|p| p.item.id.clone()))
    }

    pub fn submit(self, edit: Edit<'_>) {
        self.try_send(|s| {
            s.send(self.prepare_terminal(edit.command(&self.session())))?;
            if let Edit::FocusPane(id) = edit {
                self.shortcut.set(KeyState::default());
                if self.block().as_deref() != Some(id) {
                    self.last_search.replace(Default::default());
                }
                self.board.update(|board| board.preview_focus(id));
            }
            Ok(())
        })
    }

    pub fn select(self, session: String) {
        self.navigation.with(|h| h.cancel());
        self.dismiss();
        self.try_send(|s| s.send(Command::Select(session)))
    }

    pub fn new_tab(self) {
        if !self.connected() {
            self.open(Panel::Switch)
        } else if self.session().is_empty() {
            self.open(Panel::Ask(Dialog::NewSession))
        } else {
            self.submit(Edit::NewWindow(""))
        }
    }

    pub fn split_toward(self, direction: &str) {
        let Some((block, [_, _, w, h])) = self
            .board
            .with_untracked(|b| b.focused().map(|p| (p.item.id.clone(), p.rect)))
        else {
            return;
        };
        let dir = if direction == "auto" {
            let (width, height) = self.surface_size.get_untracked();
            if width * w >= height * h {
                "right"
            } else {
                "down"
            }
        } else {
            direction
        };
        self.try_send(|tx| {
            let cmd = self.board.with_untracked(|b| {
                b.perform(&serde_json::json!({
                    "action":"pane.split","block_id":block,"args":{"direction":dir}
                }))
            })?;
            tx.send(self.prepare_terminal(cmd))
        })
    }

    pub fn balance(self) {
        self.board.with_untracked(|board| {
            for edit in crate::balance::manual(board) {
                self.try_send(|s| s.send(edit.command(&board.identity.session)));
            }
        });
    }

    pub fn undo(self) {
        self.try_send(|s| s.send(Command::Undo))
    }

    pub fn zoom(self) {
        if let Some(b) = self.block() {
            self.submit(Edit::Zoom(&b))
        }
    }

    pub fn side(self) -> crate::theme::Layout {
        if self.sidebar.get() {
            self.settings.with(|s| s.interface.layout)
        } else {
            crate::theme::Layout::Top
        }
    }

    pub fn toggle_activity(self) {
        if self.panel.get_untracked() == Panel::Activity {
            self.dismiss();
        } else {
            self.open(Panel::Activity);
        }
    }

    pub fn toggle_sidebar(self) {
        self.animate_workspace();
        use crate::theme::{self, Layout};
        if self
            .settings
            .with_untracked(|s| s.interface.layout == Layout::Top)
        {
            theme::change(self, |s| s.interface.layout = Layout::Left);
            self.sidebar.set(true);
        } else {
            self.sidebar.update(|v| *v = !*v)
        }
        self.filter(false);
    }

    pub fn cycle_layout(self) {
        self.animate_workspace();
        use crate::theme::{self, Layout};
        let next = match untracked(|| self.side()) {
            Layout::Top => Layout::Left,
            Layout::Left => Layout::Right,
            Layout::Right => Layout::Top,
        };
        self.sidebar.set(true);
        self.filter(false);
        theme::change(self, |s| s.interface.layout = next);
    }

    pub fn filter(self, on: bool) {
        if on && untracked(|| self.side()) == crate::theme::Layout::Top {
            self.toggle_sidebar();
        }
        self.sidebar_filter.set(String::new());
        self.filtering.set(on);
    }

    pub fn reveal(self, header: bool) {
        let peek = if header {
            self.peek_header
        } else {
            self.peek_toolbar
        };
        let id = peek.get_untracked() + 1;
        peek.set(id);
        self.root.run(move || {
            set_timeout(std::time::Duration::from_secs(3), move || {
                if peek.get_untracked() == id {
                    peek.set(0);
                }
            })
        });
    }

    pub fn copy(self, text: String) {
        if text.is_empty() {
            return;
        }
        self.root.run(move || {
            let write = set_clipboard(text);
            spawn(async move {
                if matches!(write.await, ClipboardWrite::Failed) {
                    self.error.set("Clipboard unavailable".into());
                }
            });
        });
    }

    pub fn paste(self) {
        let Some(block) = self.block().filter(|_| self.connected()) else {
            return;
        };
        let generation = self.generation.get_untracked();
        let session = self.session();
        let current = move |session: &str, block: &str| {
            self.generation.get_untracked() == generation
                && self.board.with_untracked(|b| {
                    b.identity.session == session
                        && b.focused()
                            .is_some_and(|p| p.item.id == block && p.display.is_none())
                })
                && self.panel.get_untracked() == Panel::None
                && !self.native_save.get_untracked()
                && !self.filtering.get_untracked()
                && self.pending.get_untracked().is_empty()
        };
        if !current(&session, &block) {
            return;
        }
        let text = clipboard_string();
        spawn(async move {
            let text = text.await;
            if !current(&session, &block) {
                return;
            }
            if !text.is_empty() {
                if let Some(input) = self
                    .focused_terminal
                    .with(|t| t.as_ref()?.paste(self, &text))
                {
                    self.try_send(|s| s.input(&session, &block, &input));
                }
                return;
            }
            let image = clipboard_image().await;
            if current(&session, &block) {
                if let Some(image) = image {
                    self.upload_source
                        .replace(Some(UploadSource::Clipboard(image.url)));
                    self.open(Panel::Upload);
                } else {
                    self.error
                        .set("No supported image on the clipboard.".into());
                }
            }
        });
    }

    pub fn dismiss(self) {
        self.recording.set(None);
        self.import_theme.replace(false);
        if let Some(question) = self.question.replace(None) {
            question.cancel()
        }
        self.link.replace(None);
        self.form.replace(None);
        self.layout_selection.replace(None);
        self.upload_source.replace(None);
        self.history.replace(String::new());
        let parent = self.settings_parent.replace(None);
        self.panel.set(parent.map_or(Panel::None, Panel::Settings));
    }

    fn decline_link(self) {
        if self.panel.get_untracked() == Panel::Link {
            self.dismiss();
        }
    }

    pub fn open(self, panel: Panel) {
        let panel = if panel == Panel::Switch && self.settings.with_untracked(|s| s.all_hosts) {
            Panel::Sessions
        } else {
            panel
        };
        self.open_target(panel, None)
    }

    // The same pickers can be opened directly from a toolbar or from
    // Settings. Only the second path should lead back into Settings.
    fn show_panel(self, panel: Panel) {
        use crate::theme::Page;
        let parent = match (self.panel.get_untracked(), panel) {
            (Panel::Settings(_), Panel::Font) => Some(Page::Terminal),
            (Panel::Settings(_), Panel::ThemePicker) => Some(Page::Themes),
            (Panel::Settings(_), Panel::AddHost | Panel::EditHost | Panel::Phone) => {
                Some(Page::Hosts)
            }
            _ => None,
        };
        self.settings_parent.replace(parent);
        self.panel.set(panel);
    }

    pub fn tab_dialog(self, dialog: Dialog, tab: &str) {
        self.open_target(Panel::Ask(dialog), Some(tab))
    }

    fn open_target(self, panel: Panel, tab: Option<&str>) {
        if self.panel.get_untracked() == Panel::Question {
            return;
        }
        if matches!(panel, Panel::Settings(_)) {
            self.settings_filter.set(String::new());
        }
        if matches!(panel, Panel::Ask(_) | Panel::Organize(_)) && !self.connected() {
            let message = if self.host.get_untracked().is_empty() {
                "Choose a host first."
            } else {
                "Reconnect first."
            };
            self.error.set(message.into());
            return;
        }
        self.decline_link();
        if matches!(
            panel,
            Panel::Find | Panel::CopyMode | Panel::Directory | Panel::Insert | Panel::Upload
        ) && (!self.connected() || self.block().is_none())
        {
            self.error.set("Focus a connected terminal first.".into());
            return;
        }
        if panel == Panel::Upload {
            if !self.pending.get_untracked().is_empty()
                || self
                    .board
                    .with_untracked(|b| b.focused().is_some_and(|p| p.display.is_some()))
            {
                self.upload_source.replace(None);
                self.error
                    .set("Select a connected shell before uploading.".into());
                return;
            }
            self.review_target
                .replace((self.generation.get_untracked(), self.block()));
        }
        if matches!(panel, Panel::Links | Panel::QuickLook) {
            let Some(text) = self.focused_terminal.with(|active| {
                let term = active.as_ref()?;
                if panel == Panel::Links {
                    term.links(self)
                } else {
                    term.previews(self)
                }
            }) else {
                self.error
                    .set("Focus a connected terminal to search".into());
                return;
            };
            self.review_target
                .replace((self.generation.get_untracked(), self.block()));
            self.history.replace(text);
        }
        self.filter(false);
        self.shortcut.set(KeyState::default());
        if let Panel::Organize(action) = panel {
            match self.board.with_untracked(|b| action.bind(b)) {
                Ok(selection) => self.layout_selection.replace(Some(selection)),
                Err(error) => {
                    self.error.set(error.message);
                    return;
                }
            };
        }
        let form = if let Panel::Ask(which) = panel {
            match self.board.with_untracked(|board| match tab {
                Some(id) => which.bind_window(board, id),
                None => which.bind(board),
            }) {
                Ok(form) => Some(form),
                Err(e) => {
                    self.error.set(e.to_string());
                    return;
                }
            }
        } else {
            None
        };
        self.draft
            .set(form.as_ref().map(|f| f.name.clone()).unwrap_or_default());
        self.form.replace(form);
        self.address.set(String::new());
        self.show_panel(panel);
    }

    pub fn review_current(self) -> bool {
        self.connected()
            && self.pending.get_untracked().is_empty()
            && self.review_target.with(|(generation, block)| {
                *generation == self.generation.get_untracked()
                    && block.is_some()
                    && &self.block() == block
            })
    }

    pub fn review(self, url: &str, preview: bool) {
        if !self.review_current() {
            self.error
                .set("Focus the same terminal to review its links".into());
            return;
        }
        if preview {
            self.address.set(url.into());
            self.show_panel(Panel::Preview);
            return;
        }
        if let Ok(link) = mpx::rex::workspace::Link::parse(url) {
            self.link.replace(Some(OpenLink::selected(link)));
            self.open(Panel::Link);
        }
    }

    pub fn edit(self, label: String) {
        if let Ok(p) = self.profiles.get_untracked().get(&label) {
            self.editing.set(label.clone());
            self.draft.set(label);
            self.address.set(p.endpoints.join(", "));
            self.show_panel(Panel::EditHost);
        }
    }

    /// Disconnect this viewer only. Preserve the exact server and session
    /// for Reconnect without retaining an old prompt or live terminal.
    pub fn disconnect(self) {
        let Some(sender) = self.sender.get_untracked() else {
            return;
        };
        let identity = self.board.with_untracked(|b| b.identity.clone());
        self.cancel_connection();
        self.dismiss();
        self.clear_attachment(Board {
            identity,
            ..Default::default()
        });
        runtime().spawn(async move { sender.detach().await });
    }

    fn clear_attachment(self, board: Board) {
        self.generation.set(0);
        self.retry.replace(None);
        self.preferred.replace(None);
        self.focused_terminal.replace(None);
        self.pane_colors.set(Default::default());
        self.navigation.with(|h| h.cancel());
        self.balance.replace(Default::default());
        self.last_search.replace(Default::default());
        self.shortcut.set(KeyState::default());
        self.sender.set(None);
        self.board.set(board);
        self.tab_titles.set(Default::default());
        self.error.set(String::new());
        self.filter(false);
    }

    pub fn forget_connection(self, label: &str) {
        if self.pending.get_untracked() == label {
            self.cancel_connection();
        }
        if self.host.get_untracked() == label {
            self.clear_attachment(Board::default());
            self.host.set(String::new());
            self.sidebar.set(true);
        }
    }
}

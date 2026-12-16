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
    Sessions,
    Find,
    Links,
    Link,
    Question,
    Ask(Dialog),
    AddHost,
    EditHost,
    ForgetHost,
    Font,
    Appearance,
    Phone,
}

enum Destination {
    Open(Option<String>),
    Retry,
    Selected(Identity),
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub root: Owner,
    pub board: Signal<Board>,
    pub shortcut: Signal<KeyState>,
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
    launch: Signal<Option<Launch>>,
    pub error: Signal<String>,
    pub panel: Signal<Panel>,
    pub link: Stored<Option<OpenLink>>,
    pub question: Stored<Option<Question>>,
    pub focused_terminal: Stored<Option<crate::panes::Focused>>,
    pub history: Stored<String>,
    pub form: Stored<Option<Form>>,
    review_target: Stored<(u64, Option<String>)>,
    pub draft: Signal<String>,
    pub address: Signal<String>,
    pub editing: Signal<String>,
    pub sidebar: Signal<bool>,
    pub local_mouse: Signal<bool>,
    pub settings: Signal<crate::theme::Settings>,
    balance: Stored<crate::balance::History>,
    pub font: Signal<Font>,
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

impl Ui {
    pub fn new(options: AppOptions) -> Self {
        let saved = Profiles::read(&options.profile_path);
        let font = Font::read(&options.font_path);
        let settings =
            crate::preferences::read(&options.font_path.with_file_name("appearance.json"))
                .unwrap_or_default();
        let error = saved
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        Self {
            root: Owner::current(),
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
            profiles: signal(saved.unwrap_or_default()),
            options: stored(options),
            launch: signal(None),
            error: signal(error),
            panel: signal(Panel::None),
            link: stored(None),
            question: stored(None),
            focused_terminal: stored(None),
            history: stored(String::new()),
            form: stored(None),
            review_target: stored((0, None)),
            draft: signal(String::new()),
            address: signal(String::new()),
            editing: signal(String::new()),
            sidebar: signal(true),
            local_mouse: signal(false),
            settings: signal(settings),
            balance: stored(crate::balance::History::default()),
            font: signal(font),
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
            Ok(launch) => {
                let host = launch.host.clone();
                let session = launch.session.clone();
                self.profiles.set(profiles);
                self.launch.set(Some(launch));
                self.connect_to(host, Destination::Open(session))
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
        Some(launch.discover(self.profiles.get_untracked(), active))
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
        let pin = match &target {
            Destination::Open(_) => None,
            Destination::Retry => Some(self.board.with_untracked(|b| b.identity.clone())),
            Destination::Selected(id) => Some(id.clone()),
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
        let (label, endpoints) = match self.profiles.with_untracked(|p| launch.resolve(p, &label)) {
            Ok(route) => route,
            Err(e) => {
                self.error.set(e.to_string());
                return;
            }
        };
        let next = self.attempt.get_untracked() + 1;
        self.attempt.set(next);
        self.pending.set(label.clone());
        let _guard = runtime().enter();
        let mut connect = Connect::for_host(&label, endpoints, pin.as_ref(), launch.autostart);
        connect.preferred = self.preferred.get();
        let (link, events) = connect.start_desktop(if resume { self.retry.get() } else { None });
        self.root.run(move || {
            let task = spawn(self.listen(label, next, link, events));
            self.opening.replace(Some(task));
        });
    }

    // A switch only replaces the active connection on the first validated
    // view. An old stream may still deliver events while its successor opens.
    async fn listen(
        self,
        label: String,
        id: u64,
        sender: Sender,
        mut events: tokio::sync::mpsc::Receiver<Update>,
    ) {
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
                    if let Some(sender) = opening.take() {
                        self.activate(&label, id, sender);
                    }
                    self.show_board(*board);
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
                Update::Warning(reason) => self.error.set(reason),
                Update::Question(q) => self.ask(q),
                Update::QuestionEnded => self.end_question(),
                Update::Open(request) => self.request_link(request),
            }
        }
    }

    fn activate(self, label: &str, id: u64, sender: Sender) {
        self.opening.replace(None);
        self.preferred.replace(None);
        self.retry.replace(None);
        self.dismiss();
        self.error.set(String::new());
        self.pending.set(String::new());
        self.host.set(label.to_owned());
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
                Panel::Links | Panel::Find | Panel::Link
            ) {
                self.dismiss();
            }
            self.shortcut.set(KeyState::default());
        }
        self.board.set(board);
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
            s.send(edit.command(&self.session()))?;
            if let Edit::FocusPane(id) = edit {
                self.shortcut.set(KeyState::default());
                self.board.update(|board| board.preview_focus(id));
            }
            Ok(())
        })
    }

    pub fn select(self, session: String) {
        self.dismiss();
        self.try_send(|s| s.send(Command::Select(session)))
    }

    pub fn split(self, vertical: bool) {
        if let Some(b) = self.block() {
            self.submit(Edit::Split(&b, vertical))
        }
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

    pub fn toggle_sidebar(self) {
        self.sidebar.update(|v| *v = !*v)
    }

    pub fn dismiss(self) {
        if let Some(question) = self.question.replace(None) {
            question.cancel()
        }
        self.link.replace(None);
        self.form.replace(None);
        self.history.replace(String::new());
        self.panel.set(Panel::None);
    }

    fn decline_link(self) {
        if self.panel.get_untracked() == Panel::Link {
            self.dismiss();
        }
    }

    pub fn open(self, panel: Panel) {
        if self.panel.get_untracked() == Panel::Question {
            return;
        }
        if matches!(panel, Panel::Ask(_)) && !self.connected() {
            let message = if self.host.get_untracked().is_empty() {
                "Choose a host first."
            } else {
                "Reconnect first."
            };
            self.error.set(message.into());
            return;
        }
        self.decline_link();
        if matches!(panel, Panel::Find | Panel::Links) {
            let Some(text) = self
                .focused_terminal
                .with(|active| active.as_ref()?.snapshot(self, panel == Panel::Links))
            else {
                self.error
                    .set("Focus a connected terminal to search".into());
                return;
            };
            self.review_target
                .replace((self.generation.get_untracked(), self.block()));
            self.history.replace(text);
        }
        self.shortcut.set(KeyState::default());
        let form = if let Panel::Ask(which) = panel {
            match self.board.with_untracked(|board| which.bind(board)) {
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
        self.panel.set(panel);
    }

    pub fn review(self, url: &str) {
        if !self.connected()
            || !self.pending.get_untracked().is_empty()
            || !self.review_target.with(|(generation, block)| {
                *generation == self.generation.get_untracked()
                    && block.is_some()
                    && &self.block() == block
            })
        {
            self.error
                .set("Focus the same terminal to review its links".into());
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
            self.panel.set(Panel::EditHost);
        }
    }

    pub fn forget_connection(self, label: &str) {
        if self.pending.get_untracked() == label {
            self.cancel_connection();
        }
        if self.host.get_untracked() == label {
            self.generation.set(0);
            self.retry.replace(None);
            self.preferred.replace(None);
            self.focused_terminal.replace(None);
            self.shortcut.set(KeyState::default());
            self.sender.set(None);
            self.board.set(Board::default());
            self.host.set(String::new());
            self.error.set(String::new());
            self.sidebar.set(true);
        }
    }
}

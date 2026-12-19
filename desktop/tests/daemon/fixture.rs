//! Drive the real workspace with a bounded in-memory command stream.
//! The other end can change focus and topology while a picker is open.
use super::*;
pub(super) use mpx::rex::workspace::{Board, Command, Frame, Item, Pane, Update};
use mpx::rex::workspace::{Identity, Sender};
pub(super) use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

type Link = (Sender, mpsc::Receiver<Update>);
#[derive(Clone)]
pub(super) struct Connection(Arc<Mutex<Option<Link>>>);

impl Connection {
    pub(super) fn open(&self) -> Link {
        self.0.lock().unwrap().take().unwrap()
    }
}

pub(super) fn item(id: &str, label: &str) -> Item {
    Item {
        id: id.into(),
        label: label.into(),
    }
}

pub(super) fn board() -> Board {
    Board {
        identity: Identity {
            host: "machine".into(),
            instance: "one".into(),
            session: "s1".into(),
        },
        client: "desktop".into(),
        sessions: vec![item("s1", "day"), item("s2", "night")],
        windows: vec![item("w1", "Editor"), item("w2", "Build")],
        active: "w1".into(),
        panes: vec![
            Pane {
                item: item("p1", "Neovim"),
                rect: [0., 0., 0.5, 1.],
                focused: true,
                ..Default::default()
            },
            Pane {
                item: item("p2", "Logs"),
                rect: [0.5, 0., 0.5, 1.],
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

pub(super) struct Workspace {
    pub(super) app: Headless,
    pub(super) updates: mpsc::Sender<Update>,
    commands: mpsc::Receiver<Command>,
    pub(super) streams: Vec<mpsc::Sender<Result<Frame, mpx::rex::Error>>>,
    pub(super) dir: tempfile::TempDir,
}

impl Workspace {
    pub(super) fn with(board: Board) -> Result<Self, String> {
        Self::at(board, tempfile::tempdir().unwrap())
    }

    pub(super) fn left(board: Board) -> Result<Self, String> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("appearance.json"),
            r#"{"interface":{"layout":"left"}}"#,
        )
        .unwrap();
        Self::at(board, dir)
    }

    pub(super) fn at(board: Board, dir: tempfile::TempDir) -> Result<Self, String> {
        Self::mount(board, dir, |dir, link| {
            open_with(&dir.join("hosts.json"), "memory".into(), Some(link))
        })
    }

    pub(super) fn mount(
        board: Board,
        dir: tempfile::TempDir,
        start: impl FnOnce(&Path, Connection) -> Headless,
    ) -> Result<Self, String> {
        let (input, commands) = Sender::channel();
        let (updates, events) = mpsc::channel(8);
        updates.try_send(Update::State(Box::new(board))).unwrap();
        let link = Connection(Arc::new(Mutex::new(Some((input, events)))));
        let app = start(dir.path(), link);
        let mut w = Self {
            app,
            commands,
            updates,
            streams: Vec::new(),
            dir,
        };
        w.app.wait_for_within("Editor", WAIT)?;
        w.drain();
        Ok(w)
    }

    pub(super) fn drain(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        while let Ok(command) = self.commands.try_recv() {
            match command {
                Command::Watch { block, output, .. } => {
                    output
                        .try_send(Ok(Frame::Bytes(format!("live {block}").into())))
                        .unwrap();
                    self.streams.push(output);
                }
                other => commands.push(other),
            }
        }
        commands
    }

    pub(super) fn request(&mut self, method: &str) -> Value {
        let cmds = self.drain();
        cmds.iter()
            .find_map(|cmd| match cmd {
                Command::Request {
                    session,
                    method: m,
                    payload,
                } if *m == method && session == "s1" => Some(payload.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected {method} in {cmds:?}"))
    }
}

pub(super) fn pos(app: &Headless, name: &str) -> (f32, f32) {
    let layout = app
        .screen()
        .layout(name)
        .unwrap()
        .unwrap_or_else(|| panic!("missing {name}"));
    assert!(!layout.clipped && !layout.hidden, "{name} {layout:?}");
    (layout.bounds.origin.x.0, layout.bounds.origin.y.0)
}

pub(super) fn platform(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

pub(super) fn working() -> Board {
    use mpx::rex::workspace::{Location, Progress, Report};
    let mut b = board();
    b.locations = b
        .panes
        .iter()
        .map(|p| Location {
            window: "w1".into(),
            item: p.item.clone(),
        })
        .collect();
    b.locations.push(Location {
        window: "w2".into(),
        item: item("p3", "Runner"),
    });
    b.reports.insert(
        "p3".into(),
        Report {
            state: Progress::Blocked,
            text: "Approval · Blocked".into(),
        },
    );
    b.reports.insert(
        "p1".into(),
        Report {
            state: Progress::Working,
            text: "Tests · Working 30%".into(),
        },
    );
    b
}

impl Workspace {
    pub(super) fn invoke(&mut self, name: &str) -> Result<(), String> {
        self.app.press("Command palette")?;
        self.app.type_text("Search commands", name)?;
        self.app.press_key("enter")
    }
    pub(super) fn update(&mut self, next: Board, check: &str) -> Result<(), String> {
        self.updates
            .try_send(Update::State(Box::new(next)))
            .unwrap();
        self.app.wait_for_within(check, WAIT)
    }
}

pub(super) fn indexed() -> Board {
    use mpx::rex::workspace::{Location, Overview};
    let mut b = working();
    b.catalog = std::collections::BTreeMap::from([(
        "s2".into(),
        Overview {
            windows: vec![item("w3", "Build"), item("w4", "Deploy")],
            locations: vec![Location {
                window: "w4".into(),
                item: item("p4", "Production"),
            }],
        },
    )])
    .into();
    b
}

pub(super) fn night() -> Board {
    let mut other = indexed();
    let rows = other.catalog["s2"].clone();
    other.identity.session = "s2".into();
    other.windows = rows.windows;
    other.locations = rows.locations;
    other.active = "w3".into();
    other.panes = vec![Pane {
        item: item("p5", "Staging"),
        rect: [0., 0., 1., 1.],
        focused: true,
        ..Default::default()
    }];
    other.reports.clear();
    other
}

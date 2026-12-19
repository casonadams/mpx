//! A desktop can talk to many hosts. Keep this computer's shell, its
//! arguments and the default directory out of every remote request.
use crate::{preferences, state::Ui};
use mpx::rex::workspace::Command;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Defaults {
    pub folder: String,
    pub command: String,
    pub agent_socket: String,
    #[serde(skip)]
    pub agent: Option<mpx::rex::remote::AgentSocket>,
    #[serde(skip)]
    argv: Vec<String>,
}

const FILE: &str = "startup.json";

impl Defaults {
    fn checked(mut self) -> Result<Self, &'static str> {
        self.agent = if self.agent_socket.is_empty() {
            None
        } else {
            Some(
                mpx::rex::remote::AgentSocket::parse(&self.agent_socket)
                    .map_err(|_| "Enter the full path to the SSH agent socket.")?,
            )
        };
        self.argv.clear();
        for text in [&self.command, &self.folder] {
            if text.len() > 4096 || text.contains(char::is_control) {
                return Err("Use one line of up to 4096 bytes per field.");
            }
        }
        if !self.folder.is_empty() && !Path::new(&self.folder).is_absolute() {
            return Err("Enter an absolute folder path.");
        }
        if !self.command.is_empty() {
            let mut commands = mpx::cmdline::split_commands(&self.command)
                .map_err(|_| "Check the quotation marks in the startup command.")?;
            if commands.len() != 1 {
                return Err("Enter one command and its arguments.");
            }
            self.argv = commands.pop().unwrap();
            if !Path::new(&self.argv[0]).is_absolute() {
                return Err("Use the full path to the executable.");
            }
        }
        Ok(self)
    }

    pub fn read(font_path: &Path) -> Self {
        preferences::read_limit::<Self>(&font_path.with_file_name(FILE), 32768)
            .and_then(|s| s.checked().ok())
            .unwrap_or_default()
    }

    fn customize(&self, options: &mut Value) {
        if !self.argv.is_empty() && options.as_object().is_some_and(|obj| obj.is_empty()) {
            // Execute argv directly. Do not put the saved text into -c,
            // send keystrokes, or interpret dollar signs and globs.
            *options = json!({"shell":"none", "command":self.argv});
        }
    }

    fn prepare(&self, mut command: Command) -> Command {
        match &mut command {
            Command::New(label) if !self.folder.is_empty() || !self.argv.is_empty() => {
                let mut options = json!({});
                self.customize(&mut options);
                if !self.folder.is_empty() {
                    options["cwd"] = json!(self.folder);
                }
                return Command::NewLocal {
                    label: std::mem::take(label),
                    options,
                };
            }
            Command::Request {
                method: "session.new_window" | "session.new_split" | "session.new_layer",
                payload,
                ..
            } => {
                if let Some(options) = payload.pointer_mut("/layout/block/options") {
                    self.customize(options);
                }
            }
            _ => {}
        }
        command
    }
}

impl Ui {
    pub fn save_startup(self, folder: String, command: String) -> Result<(), &'static str> {
        self.save_defaults(Defaults {
            folder: folder.trim().into(),
            command: command.trim().into(),
            ..self.startup.get_untracked()
        })
    }

    pub fn save_agent(self, path: String) -> Result<(), &'static str> {
        self.save_defaults(Defaults {
            agent_socket: path.trim().into(),
            ..self.startup.get_untracked()
        })
    }

    fn save_defaults(self, next: Defaults) -> Result<(), &'static str> {
        let next = next.checked()?;
        self.options
            .with(|o| preferences::save(&o.font_path.with_file_name(FILE), &next))
            .map_err(|_| "Could not save startup settings.")?;
        self.startup.set(next);
        Ok(())
    }

    pub fn prepare_terminal(self, mut command: Command) -> Command {
        if let Command::Request {
            method: "session.new_split",
            payload,
            ..
        } = &mut command
            && payload["ratio"].is_null()
            && !self.settings.with_untracked(|s| s.auto_balance)
        {
            payload["ratio"] = json!(0.5);
        }
        if !self.verified_local() {
            return command;
        }
        self.startup.with_untracked(|prefs| prefs.prepare(command))
    }
}

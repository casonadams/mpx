//! Convert a Rex creation request to an atomic native layout edit. Parsing
//! never starts a command. All initial windows are validated before the first PTY.
mod options;
use crate::layout::{Direction, LayoutNode};
use crate::protocol::{DisplayPane, LayoutEdit, LayoutPlacement, PaneStartup, SpawnOpts};
pub(crate) use options::resolved_theme;
pub use options::{TerminalSize, theme};
use serde_json::Value;

use super::{Error, Result, SHELL, flag, id, label, required};

pub struct Plan {
    pub edit: LayoutEdit,
    pub blocks: Vec<NewBlock>,
}

#[derive(Default)]
pub struct NewBlock {
    pub cell: Option<(u16, u16)>,
    pub theme: Option<Value>,
    pub initial_input: Option<String>,
    pub name: String,
    pub block_id: String,
    pub walkthrough: Option<super::onboarding::Walkthrough>,
    pub label: String,
}

pub fn border(p: &Value) -> Result<(Direction, f32)> {
    parse_border(p, false)
}

pub(super) fn split_border(p: &Value) -> Result<(Direction, f32)> {
    parse_border(p, true)
}

fn parse_border(p: &Value, creating: bool) -> Result<(Direction, f32)> {
    let direction = match required(p, "direction")? {
        "horizontal" => Direction::Horizontal,
        "vertical" => Direction::Vertical,
        _ => return Err(Error::bad("expected horizontal or vertical")),
    };
    let ratio = match p.get("ratio") {
        None | Some(Value::Null) => 0.5,
        // Rex also accepts an explicitly zero ratio when creating a split.
        Some(value) if creating && value.as_f64() == Some(0.) => 0.5,
        Some(value) => value.as_f64().unwrap_or_default() as f32,
    };
    if !(ratio > 0. && ratio < 1.) {
        return Err(Error::bad("ratio must be greater than 0 and less than 1"));
    }
    Ok((direction, ratio))
}

/// All paths and defaults are resolved on the serving host.
pub fn plan(p: &Value, placement: LayoutPlacement, server: &str, shell: &str) -> Result<Plan> {
    let window = matches!(&placement, LayoutPlacement::Window { .. });
    let mut builder = Builder {
        panes: Vec::new(),
        blocks: Vec::new(),
        server,
        shell,
    };
    let layout = if matches!(placement, LayoutPlacement::Detached) {
        builder.block(p)?
    } else {
        builder.node(&p["layout"], 0)?
    };
    let focus = if p["focus"].is_null() {
        window
    } else {
        flag(p, "focus", window)?
    };
    Ok(Plan {
        edit: LayoutEdit {
            layout,
            panes: builder.panes,
            placement,
            focus,
        },
        blocks: builder.blocks,
    })
}

struct Builder<'a> {
    panes: Vec<SpawnOpts>,
    blocks: Vec<NewBlock>,
    server: &'a str,
    shell: &'a str,
}

impl Builder<'_> {
    fn node(&mut self, p: &Value, depth: u8) -> Result<LayoutNode> {
        if depth > 24 || self.panes.len() >= 128 {
            return Err(Error::bad("layout is too large"));
        }
        match (p.get("block"), p.get("split")) {
            (Some(block), None) => self.block(block),
            (None, Some(split)) => {
                let (direction, ratio) = border(split)?;
                let left = self.node(&split["before"], depth + 1)?;
                let right = self.node(&split["after"], depth + 1)?;
                Ok(LayoutNode::Split {
                    direction,
                    ratio,
                    left: Box::new(left),
                    right: Box::new(right),
                })
            }
            _ => Err(Error::bad("layout must have exactly one block or split")),
        }
    }

    fn walkthrough(&mut self, block: &Value) -> Result<LayoutNode> {
        let block_id = id("block");
        let name = format!("setup-{}", &block_id[block_id.len() - 10..]);
        let walkthrough = super::onboarding::Walkthrough::new(&block["options"])?;
        let label = label(block, "label", "onboarding")?;
        self.panes.push(SpawnOpts {
            name: name.clone(),
            startup: Some(Box::new(PaneStartup {
                display: Some(DisplayPane::Welcome),
                ..Default::default()
            })),
            ..Default::default()
        });
        self.blocks.push(NewBlock {
            name: name.clone(),
            block_id,
            label,
            walkthrough: Some(walkthrough),
            ..Default::default()
        });
        Ok(LayoutNode::leaf(name))
    }

    fn block(&mut self, block: &Value) -> Result<LayoutNode> {
        match required(block, "flavor")? {
            super::onboarding::FLAVOR => return self.walkthrough(block),
            SHELL => (),
            _ => return Err(Error::missing("no creator for this block flavor")),
        }
        let block_id = id("block");
        let name = format!("shell-{}", &block_id[block_id.len() - 10..]);
        let options = &block["options"];
        if !options.is_null() && !options.is_object() {
            return Err(Error::bad("options must be an object"));
        }
        let (command, args) = argv(options, self.shell)?;
        let mut startup = options::startup(options)?;
        let mut env = options::environment(&options["env"], &mut startup)?;
        let mut cell = None;
        if !options["size"].is_null() {
            let size = TerminalSize::parse(&options["size"], "columns")?;
            startup.size = Some((size.cols, size.rows));
            cell = Some(size.cell.unwrap_or(super::DEFAULT_CELL))
        }
        startup.cell = Some(cell.unwrap_or(super::DEFAULT_CELL));
        let theme = options
            .get("theme")
            .filter(|v| !v.is_null())
            .map(theme)
            .transpose()?;
        startup.theme = theme.as_ref().map(resolved_theme);
        let initial_input = options
            .get("initial_input")
            .map(|v| string(v, "initial_input"))
            .transpose()?
            .filter(|s| !s.is_empty());
        if initial_input.as_ref().is_some_and(|s| s.len() > 128 * 1024) {
            return Err(Error::bad("initial input exceeds 128 KiB"));
        }
        let shell = options["shell"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "none")
            .unwrap_or(self.shell);
        env.extend([
            ("SHELL".into(), shell.into()),
            ("REX_BLOCK".into(), block_id.clone()),
            ("REX_SERVER".into(), self.server.into()),
            ("MPX_REX_SERVER".into(), self.server.into()),
        ]);
        let cwd = options
            .get("cwd")
            .map(|s| string(s, "cwd"))
            .transpose()?
            .filter(|s| !s.is_empty());
        let close = if options["exit"]["on_completion"].is_null() {
            true
        } else {
            flag(&options["exit"], "on_completion", true)?
        };
        let label = label(block, "label", "shell")?;
        self.panes.push(SpawnOpts {
            startup: Some(Box::new(startup)),
            name: name.clone(),
            command,
            args,
            pty: true,
            cwd,
            env,
            remain_on_exit: Some(!close),
        });
        self.blocks.push(NewBlock {
            name: name.clone(),
            block_id,
            walkthrough: None,
            cell,
            theme,
            initial_input,
            label,
        });
        Ok(LayoutNode::leaf(name))
    }
}

fn string(v: &Value, what: &str) -> Result<String> {
    v.as_str()
        .filter(|s| !s.contains('\0'))
        .map(str::to_owned)
        .ok_or_else(|| Error::bad(format!("{what} must be a string without NUL")))
}

fn argv(options: &Value, default: &str) -> Result<(String, Vec<String>)> {
    let mut cmd = Vec::new();
    if let Some(c) = options.get("command").filter(|c| !c.is_null()) {
        for word in c
            .as_array()
            .ok_or_else(|| Error::bad("command must be an array"))?
        {
            cmd.push(string(word, "argument")?);
        }
        if cmd.first().is_some_and(String::is_empty) {
            return Err(Error::bad("command needs an executable"));
        }
    }
    let shell = options
        .get("shell")
        .map(|s| string(s, "shell"))
        .transpose()?
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.into());
    if !options["args"].is_null() {
        let args = options["args"]
            .as_array()
            .ok_or_else(|| Error::bad("args must be an array"))?;
        if !args.is_empty() {
            if !cmd.is_empty() || shell == "none" {
                return Err(Error::bad("args requires a shell without command"));
            }
            return Ok((
                shell,
                args.iter()
                    .map(|v| string(v, "argument"))
                    .collect::<Result<Vec<_>>>()?,
            ));
        }
    }
    let login = if options["login"].is_null() {
        !cfg!(windows) && shell != "none"
    } else {
        flag(options, "login", false)?
    };
    let interactive = flag(options, "interactive", false)?;
    if shell == "none" || (!cmd.is_empty() && !login && !interactive) {
        if cmd.is_empty() || (shell == "none" && (interactive || login)) {
            return Err(Error::bad(
                "shell none requires a command and no login or interactive flags",
            ));
        }
        return Ok((cmd.remove(0), cmd));
    }
    let mut args: Vec<String> = Vec::new();
    if login {
        args.push("-l".into());
    }
    if interactive {
        args.push("-i".into());
    }
    if !cmd.is_empty() {
        // Preserve argument boundaries even for shell metacharacters. No
        // command text is interpolated into a shell program.
        let fish = shell.rsplit('/').next() == Some("fish");
        args.push("-c".into());
        if fish {
            args.push("exec $argv".into());
        } else {
            args.extend(["exec \"$@\"".into(), shell.clone()]);
        }
        args.extend(cmd);
    }
    Ok((shell, args))
}

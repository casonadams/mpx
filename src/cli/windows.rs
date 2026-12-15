use clap::Subcommand;

use super::Commands;
use super::panes::{
    command_and_args, current_layout, daemon_call, daemon_result, keyed_call, keyed_client,
    keyed_on_target, pid_label, resolve_name, resolve_optional, spawn_opts,
};
use super::resolve::Resolved;
use super::sessions::ensure_client;
use crate::client::Client;
use crate::command::window_target;
use crate::layout::{LinkPlace, find_pane_rect};
use crate::protocol::{LayoutPreset, NewWindowOpts, Side, WindowFit, WindowResize};
use crate::tui::panes::size_move;

/// Window and pane-layout commands, flattened into `mpx` next to the pane commands.
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum WindowCommands {
    /// Create a window with a new pane (tmux new-window)
    #[command(name = "new-window")]
    NewWindow {
        /// Window label
        #[arg(short, long)]
        name: Option<String>,

        /// Working directory
        #[arg(short = 'c', long = "cwd")]
        cwd: Option<String>,

        /// Extra environment variable K=V (repeatable)
        #[arg(long = "env", value_name = "K=V")]
        env: Vec<String>,

        /// Run a supplied command inside a PTY. The default shell always uses a PTY.
        #[arg(long)]
        pty: bool,

        /// Do not focus the new window (tmux -d)
        #[arg(short = 'd', long = "detach")]
        detach: bool,

        /// Command to execute (defaults to the shell), then its arguments; options after the command are its own
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "COMMAND"
        )]
        argv: Vec<String>,
    },

    /// Close a window (defaults to the active window)
    #[command(name = "kill-window")]
    KillWindow {
        #[arg(short = 't', long = "target")]
        index: Option<usize>,
    },

    /// Rename a window
    #[command(name = "rename-window")]
    RenameWindow {
        #[arg(short = 't', long = "target")]
        index: Option<usize>,

        name: String,
    },

    /// Select a window by index
    #[command(name = "select-window")]
    SelectWindow {
        #[arg(short = 't', long = "target")]
        index: usize,
    },

    /// Switch to the previously active window
    #[command(name = "last-window")]
    LastWindow,
}

/// Pane focus, marks and layouts: the pane commands that keep every pane where it is.
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum PaneCommands {
    /// Switch to the previously focused pane
    #[command(name = "last-pane")]
    LastPane {
        /// Keep the window zoomed if it was zoomed (tmux -Z)
        #[arg(short = 'Z')]
        keep_zoom: bool,
    },

    /// Select, mark, or unmark a pane
    #[command(name = "select-pane", alias = "selectp")]
    SelectPane {
        /// Target pane (defaults to active pane)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Mark target pane (toggle if already marked)
        #[arg(short = 'm')]
        mark: bool,

        /// Clear the marked pane
        #[arg(short = 'M')]
        clear_mark: bool,

        /// Disable input to the target pane: keys typed or sent to it are dropped (tmux -d)
        #[arg(short = 'd')]
        disable_input: bool,

        /// Enable input to the target pane again (tmux -e)
        #[arg(short = 'e')]
        enable_input: bool,

        /// Keep the window zoomed if it was zoomed (tmux -Z)
        #[arg(short = 'Z')]
        keep_zoom: bool,
    },

    /// Move a pane into its own window
    #[command(name = "break-pane")]
    BreakPane {
        /// Pane to break out
        name: String,
    },

    /// Apply a layout preset (even-horizontal, even-vertical, main-vertical, main-vertical-mirrored,
    /// main-horizontal, main-horizontal-mirrored, tiled); none cycles
    #[command(name = "select-layout")]
    SelectLayout {
        preset: Option<String>,
        /// Spread the panes evenly, keeping their arrangement (tmux -E)
        #[arg(short = 'E', conflicts_with = "preset")]
        spread: bool,
    },
}

/// Moving panes: swap two panes, or join one into another pane's window.
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum PaneMoveCommands {
    /// Swap the positions of two panes (defaults to swapping active pane with marked pane)
    #[command(name = "swap-pane")]
    SwapPane {
        /// Source pane (tmux -s; defaults to marked pane or active pane)
        #[arg(long = "source")]
        source: Option<String>,

        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Keep the window zoomed if it was zoomed (tmux -Z)
        #[arg(short = 'Z')]
        keep_zoom: bool,
    },

    /// Join a pane into another pane's window, splitting the destination (tmux join-pane, move-pane)
    #[command(
        name = "join-pane",
        aliases = ["joinp", "move-pane", "movep"],
        disable_help_flag = true
    )]
    JoinPane {
        /// Print help
        #[arg(long, action = clap::ArgAction::Help)]
        help: Option<bool>,

        /// Pane to move (defaults to the marked pane)
        #[arg(long = "source")]
        source: Option<String>,

        /// Pane to join it to (defaults to the active pane)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Join side by side (tmux -h); the default joins stacked
        #[arg(short = 'h', conflicts_with = "vertical")]
        horizontal: bool,

        /// Join stacked (tmux -v, the default)
        #[arg(short = 'v')]
        vertical: bool,

        /// Keep the active pane active (tmux -d)
        #[arg(short = 'd', long = "detach")]
        detach: bool,
    },
}

/// Resizing a pane, or zooming its window.
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum ResizeCommands {
    /// Resize a pane: -L/-R/-U/-D move its border by AMOUNT cells; -x/-y set the size
    #[command(name = "resize-pane")]
    ResizePane {
        /// Pane to resize (defaults to the active pane)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Move the left border by AMOUNT cells (tmux -L)
        #[arg(short = 'L')]
        left: bool,

        /// Move the right border by AMOUNT cells (tmux -R)
        #[arg(short = 'R')]
        right: bool,

        /// Move the top border by AMOUNT cells (tmux -U)
        #[arg(short = 'U')]
        up: bool,

        /// Move the bottom border by AMOUNT cells (tmux -D)
        #[arg(short = 'D')]
        down: bool,

        /// Absolute width in columns
        #[arg(short = 'x')]
        width: Option<u16>,

        /// Absolute height in rows
        #[arg(short = 'y')]
        height: Option<u16>,

        /// Cells to move (default 1)
        amount: Option<u16>,

        /// Zoom the window of the target pane, or unzoom it (tmux -Z); takes no other resize flag
        #[arg(
            short = 'Z',
            conflicts_with_all = ["left", "right", "up", "down", "width", "height", "amount"]
        )]
        zoom: bool,
    },
}

/// Restarting a pane's process or every pane of a window.
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum RespawnCommands {
    /// Restart a pane's process in place (tmux respawn-pane)
    #[command(name = "respawn-pane", alias = "respawnp")]
    RespawnPane {
        /// Pane to restart (defaults to the active pane)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Kill the running process first (tmux -k)
        #[arg(short = 'k')]
        kill: bool,

        /// Working directory for the new process (tmux -c)
        #[arg(short = 'c', long = "cwd")]
        cwd: Option<String>,

        /// Command to run, then its arguments (default: the pane's own command)
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "COMMAND"
        )]
        argv: Vec<String>,
    },

    /// Restart every pane of a window (tmux respawn-window)
    #[command(name = "respawn-window", alias = "respawnw")]
    RespawnWindow {
        /// Window index (defaults to the active window)
        #[arg(short = 't', long = "target")]
        target: Option<usize>,

        /// Kill running processes first (tmux -k)
        #[arg(short = 'k')]
        kill: bool,

        /// Working directory for the new processes (tmux -c)
        #[arg(short = 'c', long = "cwd")]
        cwd: Option<String>,

        /// Command to run in each pane, then its arguments (default: each pane's own command)
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "COMMAND"
        )]
        argv: Vec<String>,
    },
}

/// Window order: rotating panes, exchanging and moving windows, and the window commands that are
/// not supported.
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum WindowOrderCommands {
    /// Rotate the panes of the active window through its layout slots (tmux rotate-window)
    #[command(name = "rotate-window", alias = "rotatew")]
    RotateWindow {
        /// Rotate downward (tmux -D)
        #[arg(short = 'D', conflicts_with = "up")]
        down: bool,

        /// Rotate upward (tmux -U, the default)
        #[arg(short = 'U')]
        up: bool,

        /// Keep the window zoomed if it was zoomed (tmux -Z)
        #[arg(short = 'Z')]
        keep_zoom: bool,
    },

    /// Exchange two windows by index (tmux swap-window)
    #[command(name = "swap-window", alias = "swapw")]
    SwapWindow {
        /// Window to swap (defaults to the active window)
        #[arg(long = "source")]
        source: Option<usize>,

        /// Window to swap it with
        #[arg(short = 't', long = "target")]
        target: usize,
    },

    /// Move a window to another index (tmux move-window)
    #[command(name = "move-window", alias = "movew")]
    MoveWindow {
        /// Window to move (defaults to the active window)
        #[arg(long = "source")]
        source: Option<usize>,

        /// Index to move it to
        #[arg(short = 't', long = "target")]
        target: usize,
    },
}

/// Window linking and sizing: a window shown at several indices, and a size of its own (tmux
/// link-window, unlink-window, resize-window).
#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum WindowLinkCommands {
    /// Show a window at another index as well (tmux link-window)
    #[command(name = "link-window", alias = "linkw")]
    LinkWindow {
        /// Window to link (defaults to the active window): N, or session:N of this session
        #[arg(long = "source")]
        source: Option<String>,

        /// Index to link it at (defaults to the lowest free one): N, or session:N of this session
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Link after the target index, moving the indices in the way up (tmux -a)
        #[arg(short = 'a', long = "after", conflicts_with = "before")]
        after: bool,

        /// Link before the target index, moving it and the indices after it up (tmux -b)
        #[arg(short = 'b', long = "before")]
        before: bool,

        /// Unlink the window at the target index first when it is taken (tmux -k)
        #[arg(short = 'k', long = "kill")]
        kill: bool,

        /// Keep the active window as it is (tmux -d)
        #[arg(short = 'd', long = "detached")]
        detached: bool,
    },

    /// Remove one index of a window; the window stays at its other indices (tmux unlink-window)
    #[command(name = "unlink-window", alias = "unlinkw")]
    UnlinkWindow {
        /// Index to remove (defaults to the active window)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Kill the window when this is its only index (tmux -k)
        #[arg(short = 'k', long = "kill")]
        kill: bool,
    },

    /// Give a window a size of its own, overriding the attached clients (tmux resize-window)
    #[command(name = "resize-window", alias = "resizew")]
    ResizeWindow {
        /// Window to resize (defaults to the active window)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Width in cells (tmux -x)
        #[arg(short = 'x', long = "width")]
        width: Option<u16>,

        /// Height in cells (tmux -y)
        #[arg(short = 'y', long = "height")]
        height: Option<u16>,

        /// Size to the largest attached client (tmux -A)
        #[arg(short = 'A', conflicts_with = "smallest")]
        largest: bool,

        /// Size to the smallest attached client (tmux -a)
        #[arg(short = 'a')]
        smallest: bool,

        /// Move the left border by ADJUSTMENT cells (tmux -L)
        #[arg(short = 'L', conflicts_with_all = ["right", "up", "down"])]
        left: bool,

        /// Move the right border by ADJUSTMENT cells (tmux -R)
        #[arg(short = 'R', conflicts_with_all = ["up", "down"])]
        right: bool,

        /// Move the top border by ADJUSTMENT cells (tmux -U)
        #[arg(short = 'U', conflicts_with = "down")]
        up: bool,

        /// Move the bottom border by ADJUSTMENT cells (tmux -D)
        #[arg(short = 'D')]
        down: bool,

        /// Cells to adjust by (default 1)
        #[arg(value_name = "ADJUSTMENT")]
        adjustment: Option<u16>,
    },
}

/// Arguments of `mpx resize-pane`.
pub struct ResizeRequest {
    pub target: Option<String>,
    pub side: Option<Side>,
    pub width: Option<u16>,
    pub height: Option<u16>,
    pub amount: Option<u16>,
}

/// Runs a window or pane-layout command of `cli::Commands`, routed to its group.
pub async fn run(cmd: Commands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        Commands::Window(cmd) => run_window(cmd, r).await,
        Commands::Pane(cmd) => run_pane(cmd, r).await,
        Commands::PaneMove(cmd) => run_pane_move(cmd, r).await,
        Commands::Resize(cmd) => run_resize(cmd, r).await,
        Commands::Respawn(cmd) => run_respawn(cmd, r).await,
        Commands::WindowOrder(cmd) => run_window_order(cmd, r).await,
        Commands::WindowLink(cmd) => run_window_link(cmd, r).await,
        _ => Err("command is not routed".to_string()),
    }
}

async fn run_window(cmd: WindowCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        WindowCommands::NewWindow {
            name,
            cwd,
            env,
            pty,
            detach,
            argv,
        } => {
            let req = NewWindowRequest {
                name,
                cwd,
                env,
                pty,
                focus: !detach,
                argv,
            };
            new_window(r, req).await
        }
        WindowCommands::KillWindow { index } => {
            keyed_call(r, "kill-window", async |c| c.kill_window(index).await).await
        }
        WindowCommands::RenameWindow { index, name } => {
            keyed_call(r, "rename-window", async |c| {
                c.rename_window(index, &name).await
            })
            .await
        }
        WindowCommands::SelectWindow { index } => {
            daemon_call(r, "select-window", async |c| c.select_window(index).await).await
        }
        WindowCommands::LastWindow => {
            daemon_call(r, "last-window", async |c| c.last_window().await).await
        }
    }
}

/// Pane focus, marks, breaks and layouts.
async fn run_pane(cmd: PaneCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        PaneCommands::LastPane { keep_zoom } => {
            daemon_call(r, "last-pane", async |c| c.focus_last_with(keep_zoom).await).await
        }
        PaneCommands::SelectPane {
            target,
            mark,
            clear_mark,
            disable_input,
            enable_input,
            keep_zoom,
        } => {
            let input = (disable_input || enable_input).then_some(disable_input);
            let flags = SelectPaneFlags {
                mark,
                clear_mark,
                input,
                keep_zoom,
            };
            select_pane(r, target.as_deref(), flags).await
        }
        PaneCommands::BreakPane { name } => {
            daemon_call(r, "break-pane", async |c| c.break_pane(&name).await).await
        }
        PaneCommands::SelectLayout { preset, spread } => {
            select_layout(r, preset.as_deref(), spread).await
        }
    }
}

async fn run_pane_move(cmd: PaneMoveCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        PaneMoveCommands::SwapPane {
            source,
            target,
            keep_zoom,
        } => swap(r, source.as_deref(), target.as_deref(), keep_zoom).await,
        PaneMoveCommands::JoinPane {
            source,
            target,
            horizontal,
            detach,
            ..
        } => join_pane(r, source, target, horizontal, detach).await,
    }
}

async fn run_resize(cmd: ResizeCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        ResizeCommands::ResizePane {
            target,
            left,
            right,
            up,
            down,
            width,
            height,
            amount,
            zoom,
        } => {
            if zoom {
                return zoom_pane(r, target).await;
            }
            let req = ResizeRequest {
                target,
                side: side_flag("resize-pane", left, right, up, down)?,
                width,
                height,
                amount,
            };
            resize(r, req).await
        }
    }
}

async fn run_respawn(cmd: RespawnCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        RespawnCommands::RespawnPane {
            target,
            kill,
            cwd,
            argv,
        } => {
            keyed_on_target(
                r,
                target.as_deref(),
                "respawn-pane",
                true,
                async |c, name| c.respawn(&name, kill, cwd, respawn_command(argv)).await,
            )
            .await
        }
        RespawnCommands::RespawnWindow {
            target,
            kill,
            cwd,
            argv,
        } => {
            keyed_call(r, "respawn-window", async |c| {
                c.respawn_window(target, kill, cwd, respawn_command(argv))
                    .await
            })
            .await
        }
    }
}

async fn run_window_order(cmd: WindowOrderCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        WindowOrderCommands::RotateWindow {
            down, keep_zoom, ..
        } => {
            daemon_call(r, "rotate-window", async |c| {
                c.rotate_window(down, keep_zoom).await
            })
            .await
        }
        WindowOrderCommands::SwapWindow { source, target } => swap_window(r, source, target).await,
        WindowOrderCommands::MoveWindow { source, target } => move_window(r, source, target).await,
    }
}

/// Runs a window link, unlink or resize command against the session's daemon.
async fn run_window_link(cmd: WindowLinkCommands, r: &Resolved) -> Result<i32, String> {
    match cmd {
        WindowLinkCommands::LinkWindow {
            source,
            target,
            after,
            before,
            kill,
            detached,
        } => {
            let src = window_ref(source, &r.session)?;
            let dst = window_ref(target, &r.session)?;
            let place = LinkPlace {
                after,
                before,
                kill,
                detached,
            };
            daemon_call(r, "link-window", async |c| {
                c.link_window(src, dst, place).await
            })
            .await
        }
        WindowLinkCommands::UnlinkWindow { target, kill } => {
            let index = window_ref(target, &r.session)?;
            daemon_call(r, "unlink-window", async |c| {
                c.unlink_window(index, kill).await
            })
            .await
        }
        WindowLinkCommands::ResizeWindow {
            target,
            width,
            height,
            largest,
            smallest,
            left,
            right,
            up,
            down,
            adjustment,
        } => {
            let index = window_ref(target, &r.session)?;
            let resize = WindowResize {
                width,
                height,
                side: side_flag("resize-window", left, right, up, down)?,
                cells: adjustment,
                fit: window_fit(largest, smallest),
            };
            daemon_call(r, "resize-window", async |c| {
                c.resize_window(index, resize).await
            })
            .await
        }
    }
}

/// The border a resize moves: the one of the single direction flag given.
fn side_flag(
    command: &str,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
) -> Result<Option<Side>, String> {
    Ok(match (left, right, up, down) {
        (false, false, false, false) => None,
        (true, false, false, false) => Some(Side::Left),
        (false, true, false, false) => Some(Side::Right),
        (false, false, true, false) => Some(Side::Up),
        (false, false, false, true) => Some(Side::Down),
        _ => return Err(format!("{command}: give one of -L, -R, -U or -D")),
    })
}

/// The size a resize fits the window to: the largest or the smallest attached client.
fn window_fit(largest: bool, smallest: bool) -> Option<WindowFit> {
    match (largest, smallest) {
        (true, _) => Some(WindowFit::Largest),
        (_, true) => Some(WindowFit::Smallest),
        _ => None,
    }
}

/// A window index for a link, unlink or resize flag: `N`, or `session:N` naming this session. A
/// window of another session is refused: each session runs in its own daemon, so its windows cannot
/// be shared.
fn window_ref(raw: Option<String>, session: &str) -> Result<Option<usize>, String> {
    raw.map(|raw| window_target(&raw, Some(session)))
        .transpose()
}

/// The command a respawn runs, or `None` to keep each pane's own command.
fn respawn_command(argv: Vec<String>) -> Option<Vec<String>> {
    (!argv.is_empty()).then_some(argv)
}

/// Arguments of `mpx new-window`.
pub struct NewWindowRequest {
    pub name: Option<String>,
    pub cwd: Option<String>,
    pub env: Vec<String>,
    pub pty: bool,
    pub focus: bool,
    pub argv: Vec<String>,
}

async fn new_window(r: &Resolved, req: NewWindowRequest) -> Result<i32, String> {
    // As in the TUI, leave the implicit command and an omitted name
    // empty. The daemon chooses its configured shell and a fresh name.
    let implicit = req.argv.is_empty();
    let (command, args) = command_and_args(req.argv).unwrap_or_default();
    let name = req.name.clone().or_else(|| implicit.then(String::new));
    let mut client = keyed_client(r).await?;
    let spawn = spawn_opts(name, command, args, implicit || req.pty, req.cwd, &req.env)?;
    let info = daemon_result(
        client
            .new_window(NewWindowOpts {
                name: req.name,
                spawn,
                focus: req.focus,
            })
            .await,
        "new-window",
    )?;
    println!(
        "Window created: '{}' (pid: {})",
        info.name,
        pid_label(info.pid)
    );
    Ok(0)
}

/// The flags of `select-pane`, bundled so the handler stays under the parameter budget.
struct SelectPaneFlags {
    mark: bool,
    clear_mark: bool,
    input: Option<bool>,
    keep_zoom: bool,
}

async fn select_pane(
    r: &Resolved,
    target: Option<&str>,
    flags: SelectPaneFlags,
) -> Result<i32, String> {
    let SelectPaneFlags {
        mark,
        clear_mark,
        input,
        keep_zoom,
    } = flags;
    let mut client = ensure_client(r).await?;
    if clear_mark {
        daemon_result(client.mark_pane(None, true).await, "select-pane")?;
    } else if mark {
        let name = resolve_optional(&mut client, target).await?;
        daemon_result(
            client.mark_pane(name.as_deref(), false).await,
            "select-pane",
        )?;
    } else if let Some(off) = input {
        let name = resolve_optional(&mut client, target).await?;
        daemon_result(client.input_off(name.as_deref(), off).await, "select-pane")?;
    } else if let Some(target) = target {
        let name = resolve_name(&mut client, Some(target)).await?;
        daemon_result(client.focus_with(&name, keep_zoom).await, "select-pane")?;
    }
    Ok(0)
}

async fn swap(
    r: &Resolved,
    source: Option<&str>,
    target: Option<&str>,
    keep_zoom: bool,
) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    let a = resolve_optional(&mut client, source).await?;
    let b = resolve_optional(&mut client, target).await?;
    daemon_result(
        client
            .swap_pane_targets(a.as_deref(), b.as_deref(), keep_zoom)
            .await,
        "swap-pane",
    )?;
    Ok(0)
}

async fn select_layout(r: &Resolved, preset: Option<&str>, spread: bool) -> Result<i32, String> {
    if spread {
        return daemon_call(r, "select-layout", async |c| c.spread_layout().await).await;
    }
    let preset = preset
        .map(|name| LayoutPreset::parse(name).ok_or_else(|| format!("unknown layout: {name}")))
        .transpose()?;
    daemon_call(r, "select-layout", async |c| c.select_layout(preset).await).await
}

/// `resize-pane -x/-y`: moves the split borders beside the pane so it gets that size, as tmux
/// does, which every attached terminal then lays out. A pane with no border to move in a
/// direction (alone in its window) has its terminal set to that size instead.
async fn resize_to(
    client: &mut Client,
    name: &str,
    width: Option<u16>,
    height: Option<u16>,
) -> Result<(), String> {
    let viewport = crate::tui::terminal::size();
    let (panes, dividers, _) = current_layout(client).await?;
    let mut direct = (None, None);
    let mut moved = false;
    for (vertical, size) in [(true, width), (false, height)] {
        let Some(size) = size else { continue };
        match size_move(&dividers, &panes, name, vertical, size) {
            Some((pane, side, cells)) => {
                client.resize_split(&pane, side, cells, viewport).await?;
                moved = true;
            }
            None if vertical => direct.0 = Some(size),
            None => direct.1 = Some(size),
        }
    }
    if direct == (None, None) {
        return Ok(());
    }
    let rect = if moved {
        find_pane_rect(&current_layout(client).await?.0, name)
    } else {
        find_pane_rect(&panes, name)
    }
    .ok_or_else(|| format!("can't find pane: {name}"))?;
    let cols = direct.0.unwrap_or(rect.width);
    let rows = direct.1.unwrap_or(rect.height);
    client.resize_pane(name, cols, rows).await
}

async fn resize(r: &Resolved, req: ResizeRequest) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    let name = resolve_name(&mut client, req.target.as_deref()).await?;
    if req.width.is_some() || req.height.is_some() {
        let resized = resize_to(&mut client, &name, req.width, req.height).await;
        daemon_result(resized, "resize-pane")?;
        return Ok(0);
    }
    let side = req
        .side
        .ok_or_else(|| "resize-pane needs -L, -R, -U, -D, or -x/-y".to_string())?;
    daemon_result(
        client
            .resize_split(
                &name,
                side,
                req.amount.unwrap_or(1),
                crate::tui::terminal::size(),
            )
            .await,
        "resize-pane",
    )?;
    Ok(0)
}

async fn zoom_pane(r: &Resolved, target: Option<String>) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    let name = resolve_optional(&mut client, target.as_deref()).await?;
    daemon_result(client.zoom(name.as_deref(), None).await, "resize-pane")?;
    Ok(0)
}

/// The window a swap or move acts on: `source`, or the active window when none is given.
async fn source_window(client: &mut Client, source: Option<usize>) -> Result<usize, String> {
    match source {
        Some(index) => Ok(index),
        None => current_layout(client)
            .await?
            .2
            .into_iter()
            .find(|tab| tab.is_active)
            .map(|tab| tab.index)
            .ok_or_else(|| "no active window".to_string()),
    }
}

async fn join_pane(
    r: &Resolved,
    source: Option<String>,
    target: Option<String>,
    side_by_side: bool,
    detach: bool,
) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    let src = match source {
        Some(s) => resolve_name(&mut client, Some(&s)).await?,
        None => current_layout(&mut client)
            .await?
            .2
            .into_iter()
            .find_map(|tab| tab.marked_pane)
            .ok_or_else(|| "no marked pane".to_string())?,
    };
    let dst = resolve_name(&mut client, target.as_deref()).await?;
    daemon_result(
        client.join_pane(&src, &dst, side_by_side, detach).await,
        "join-pane",
    )?;
    Ok(0)
}

async fn swap_window(r: &Resolved, source: Option<usize>, target: usize) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    let from = source_window(&mut client, source).await?;
    daemon_result(client.swap_window(from, target).await, "swap-window")?;
    Ok(0)
}

async fn move_window(r: &Resolved, source: Option<usize>, target: usize) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    let from = source_window(&mut client, source).await?;
    daemon_result(client.move_window(from, target).await, "move-window")?;
    Ok(0)
}

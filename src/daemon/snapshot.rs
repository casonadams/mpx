//! Builds the persisted session snapshot from the workspace and the live panes. Pure: the caller
//! gathers the pane facts (live cwd, process) and the clock.
use std::collections::HashMap;

use crate::layout::{LayoutNode, Window, Workspace};
use crate::protocol::SpawnOpts;
use crate::store::{PaneSnapshot, SNAPSHOT_VERSION, SessionSnapshot, WindowSnapshot};

/// What the snapshot knows about one pane in the layout.
#[derive(Debug, Clone)]
pub struct PaneRecord {
    pub name: String,
    /// The spawn options the pane was started with (user environment only).
    pub opts: SpawnOpts,
    pub running: bool,
    /// Live working directory when the snapshot was taken.
    pub cwd: Option<String>,
    pub resume_rule: Option<String>,
    pub session_id: Option<String>,
}

/// Snapshot of the running panes, one entry per index. Exited panes leave the layout, windows
/// without running panes are dropped, and the active index follows its window when it survives. A
/// window linked at several indices saves its panes once, at its first index; the others point
/// at that entry.
pub fn build_snapshot(
    session: &str,
    saved_ms: u64,
    clean_shutdown: bool,
    ws: &Workspace,
    panes: &[PaneRecord],
) -> SessionSnapshot {
    let live: HashMap<_, _> = panes
        .iter()
        .rev()
        .filter(|p| p.running)
        .map(|p| (p.name.as_str(), p))
        .collect();
    let mut windows: Vec<WindowSnapshot> = Vec::new();
    let mut first_entry: HashMap<usize, usize> = HashMap::new();
    let mut active_window = None;
    let mut last_window = None;
    for (idx, (link, win)) in ws.linked().enumerate() {
        let shares = first_entry.get(&link.window).copied();
        let mut window_panes = Vec::new();
        let (layout, focused) = if let Some(first) = shares {
            let saved = &windows[first];
            (saved.layout.clone(), saved.focused.clone())
        } else {
            let Some(layout) = live_layout(win, &live, &mut window_panes) else {
                continue;
            };
            let focused = win.focused.clone().filter(|name| layout.has_leaf(name));
            (layout, focused)
        };
        let entry = windows.len();
        first_entry.entry(link.window).or_insert(entry);
        if idx == ws.active_idx {
            active_window = Some(entry);
        }
        if Some(idx) == ws.last_window {
            last_window = Some(entry);
        }
        windows.push(WindowSnapshot {
            number: Some(link.number),
            name: win.name.clone(),
            renamed: win.renamed,
            layout,
            focused,
            panes: window_panes,
            shares,
        });
    }
    SessionSnapshot {
        version: SNAPSHOT_VERSION,
        session: session.to_string(),
        saved_ms,
        clean_shutdown,
        active_window: active_window.unwrap_or(0),
        last_window,
        windows,
        environment: Vec::new(),
    }
}

fn live_layout(
    window: &Window,
    live: &HashMap<&str, &PaneRecord>,
    panes: &mut Vec<PaneSnapshot>,
) -> Option<LayoutNode> {
    window.root.clone()?.retain_leaves(&mut |name| {
        let Some(record) = live.get(name) else {
            return false;
        };
        panes.push(pane_snapshot(record));
        true
    })
}

fn pane_snapshot(pane: &PaneRecord) -> PaneSnapshot {
    PaneSnapshot {
        program: None,
        startup: pane.opts.startup.clone(),
        name: pane.name.clone(),
        command: pane.opts.command.clone(),
        args: pane.opts.args.clone(),
        pty: pane.opts.pty,
        cwd: pane.cwd.clone().or_else(|| pane.opts.cwd.clone()),
        env: pane.opts.env.clone(),
        remain_on_exit: pane.opts.remain_on_exit,
        resume_rule: pane.resume_rule.clone(),
        session_id: pane.session_id.clone(),
    }
}

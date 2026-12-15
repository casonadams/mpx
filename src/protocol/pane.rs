use crate::layout::Direction;
pub use crate::layout::tree::{LayoutPreset, Side};
use serde::{Deserialize, Serialize};

use super::default_true;
use super::node::SpawnOpts;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplitOpts {
    pub target: Option<String>,
    pub spawn: SpawnOpts,
    pub direction: Direction,
    /// Size of the new pane as a percentage of the split target (tmux `-l N%`).
    pub percent: Option<u8>,
    #[serde(default = "default_true")]
    pub focus: bool,
    /// Keeps the window zoomed when it was zoomed (tmux `split-window -Z`).
    #[serde(default)]
    pub keep_zoom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum PaneRequest {
    Split(SplitOpts),
    FocusNext,
    /// `keep_zoom` (tmux `-Z`) leaves a zoomed window zoomed; otherwise focusing another pane
    /// unzooms it.
    FocusLast {
        #[serde(default)]
        keep_zoom: bool,
    },
    Focus {
        name: String,
        #[serde(default)]
        keep_zoom: bool,
    },
    /// Zooms or unzooms the window of pane `pane` (the active pane when `None`), focusing that
    /// pane first (tmux `resize-pane -Z`). `on` sets the state; `None` toggles it.
    Zoom {
        pane: Option<String>,
        on: Option<bool>,
    },
    /// Zoom the focused pane in its own window without selecting it.
    ZoomWindow {
        pane: String,
        on: Option<bool>,
    },
    /// Move the split border of a pane by `cells` towards `side` (tmux resize-pane -L/-R/-U/-D).
    ResizeSplit {
        name: String,
        side: Side,
        cells: u16,
        width: u16,
        height: u16,
    },
    /// Exchanges two panes. `keep_zoom` (tmux `-Z`) leaves a zoomed window zoomed.
    SwapPane {
        a: Option<String>,
        b: Option<String>,
        #[serde(default)]
        keep_zoom: bool,
    },
    /// Exchange positions while keeping input and zoom on the same shell.
    SwapBlocks {
        a: String,
        b: String,
    },
    /// Mark or unmark a pane. If `name` is None, targets the currently active pane.
    /// If `clear` is true (-M), clears the marked pane unconditionally.
    MarkPane {
        name: Option<String>,
        #[serde(default)]
        clear: bool,
    },
    /// Turns input to a pane off (`off`, tmux `select-pane -d`) or back on (`-e`). If `name` is None,
    /// targets the currently active pane. While off, keys sent to the pane are dropped.
    InputOff {
        name: Option<String>,
        off: bool,
    },
    BreakPane {
        name: String,
    },
    /// Moves pane `src` next to `dst`, splitting `dst` side by side or stacked (tmux `join-pane`).
    Join {
        src: String,
        dst: String,
        side_by_side: bool,
        /// `detach` (tmux `-d`) keeps the pane that was active before the join active.
        #[serde(default)]
        detach: bool,
    },
    SelectLayout {
        /// `None` cycles to the next preset.
        preset: Option<LayoutPreset>,
    },
    /// Spreads the active window's panes evenly, keeping their arrangement (`select-layout -E`).
    SpreadLayout,
    /// Turns `synchronize-panes` on or off for window `window` (the active window when `None`);
    /// `on` None toggles it.
    Synchronize {
        window: Option<usize>,
        on: Option<bool>,
    },
}

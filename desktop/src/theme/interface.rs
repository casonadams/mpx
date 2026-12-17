use super::Ui;
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Layout {
    Top,
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IconColor {
    #[default]
    Always,
    ActivePanes,
    ActiveTabs,
    Never,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShellIcon {
    #[default]
    Default,
    Theme,
    Accent,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SidebarGesture {
    Off,
    #[default]
    Swipe,
    OptionSwipe,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Visibility {
    #[default]
    Always,
    Hover,
    Hidden,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Highlight {
    #[default]
    Accent,
    Red,
    Green,
    Blue,
    Yellow,
    Cyan,
    Magenta,
    Text,
}

impl Highlight {
    pub fn color(self, palette: &super::Palette) -> u32 {
        match self {
            Self::Accent => palette.accent,
            Self::Text => palette.text,
            Self::Red => palette.ansi[1],
            Self::Green => palette.ansi[2],
            Self::Blue => palette.ansi[4],
            Self::Yellow => palette.ansi[3],
            Self::Cyan => palette.ansi[6],
            Self::Magenta => palette.ansi[5],
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Motion {
    Off,
    #[default]
    Snappy,
    Natural,
}

impl Motion {
    pub fn duration(self) -> f32 {
        if reduce_motion() {
            return 0.;
        }
        match self {
            Self::Off => 0.,
            Self::Snappy => 115.,
            Self::Natural => 210.,
        }
    }
}

/// Window-specific appearance is independent of the terminal palette.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct QuickStyle {
    pub custom: bool,
    pub compact: bool,
    pub toolbar: Visibility,
    pub glass: bool,
    pub transparency: u8,
}

impl Default for QuickStyle {
    fn default() -> Self {
        Self {
            custom: false,
            compact: true,
            toolbar: Visibility::Hover,
            glass: true,
            transparency: 30,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Interface {
    pub glass: bool,
    pub transparency: u8,
    pub quick: QuickStyle,
    pub motion: Motion,
    pub fade_border: bool,
    pub minimized: Corner,
    pub fill: super::Fill,
    pub include_header: bool,
    pub vim_lists: bool,
    pub gestures: bool,
    pub sidebar_gesture: SidebarGesture,
    pub layout: Layout,
    pub toolbar: Visibility,
    pub headers: Visibility,
    pub compact: bool,
    pub highlight: bool,
    pub border: Highlight,
    pub border_opacity: u8,
    pub inactive_opacity: u8,
    pub surface_opacity: u8,
    pub padding_x: u8,
    pub padding_y: u8,
    pub sidebar_size: u8,
    pub sidebar_width: u16,
    pub numbered_tabs: bool,
    pub sidebar_icons: u8,
    pub strip_icons: u8,
    pub undo_time: mpx::rex::workspace::UndoTime,
    pub close_session: bool,
    pub fill_tabs: bool,
    pub icon_color: IconColor,
    pub shell_icon: ShellIcon,
    pub tint: bool,
    pub show_dimensions: bool,
    pub show_directory: bool,
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            glass: false,
            transparency: 30,
            quick: QuickStyle::default(),
            motion: Motion::default(),
            fade_border: true,
            minimized: Corner::default(),
            fill: super::Fill::Off,
            include_header: false,
            vim_lists: true,
            gestures: true,
            sidebar_gesture: SidebarGesture::Swipe,
            layout: Layout::Left,
            toolbar: Visibility::Always,
            headers: Visibility::Always,
            compact: false,
            highlight: true,
            border: Highlight::Accent,
            border_opacity: 65,
            inactive_opacity: 70,
            surface_opacity: 90,
            padding_x: 8,
            padding_y: 2,
            sidebar_size: 13,
            sidebar_width: 236,
            numbered_tabs: false,
            sidebar_icons: 1,
            strip_icons: 1,
            undo_time: Default::default(),
            close_session: false,
            fill_tabs: false,
            icon_color: IconColor::Always,
            shell_icon: ShellIcon::Default,
            tint: true,
            show_dimensions: true,
            show_directory: true,
        }
    }
}

impl Ui {
    /// Keep the shared preferences intact when Quick Terminal has overrides.
    pub(crate) fn interface(self) -> Interface {
        let mut style = self.settings.with(|s| s.interface);
        if self.quick && style.quick.custom {
            style.compact = style.quick.compact;
            style.toolbar = style.quick.toolbar;
            style.glass = style.quick.glass;
            style.transparency = style.quick.transparency;
        }
        style.glass &= apple_keys();
        style
    }

    /// Ask the native compositor to move existing views once. The terminal
    /// still measures and reports its final size in a single layout pass.
    pub(crate) fn animate_workspace(self) {
        use nsh_core::{LayoutAnimation, LayoutCurve, LayoutTransition};
        let duration = self
            .settings
            .with_untracked(|s| s.interface.motion.duration());
        if duration > 0. {
            let change = LayoutTransition::new(LayoutCurve::EaseOut, duration);
            nsh_core::element::animate_layout(LayoutAnimation {
                update: Some(change),
                ..LayoutAnimation::default()
            });
        }
    }
}

impl Interface {
    pub fn transparency(self) -> f32 {
        if self.glass {
            f32::from(self.transparency.min(70)) / 100.
        } else {
            0.
        }
    }
}

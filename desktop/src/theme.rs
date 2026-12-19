//! Named themes replace pane defaults in the viewer. System also follows
//! the shell's palette. Explicit RGB text stays with its application.
use crate::{preferences, state::Ui};
use nsh_core::{
    element::{dark, global, set_tokens},
    prelude::*,
};
use serde::{Deserialize, Serialize};

pub(crate) mod dialog;
mod interface;
mod palette;
pub(crate) mod picker;
pub(crate) use palette::PaneColors;
mod rendering;
mod terminal;
mod walh;
pub(crate) use rendering::readable;
pub use rendering::{Fill, Rendering};
pub use walh::WalhTheme;
mod import;
pub(crate) use dialog::{Page, dialog};
pub use import::Imported;
pub(crate) use import::Library;
pub use import::TerminalColors;
pub(crate) use interface::{
    Corner, Highlight, IconColor, Interface, Layout, Motion, ShellIcon, SidebarGesture, Visibility,
};
pub use terminal::Blink;
pub(crate) use terminal::Terminal;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    #[default]
    Graphite,
    Paper,
    Midnight,
    Dusk,
    Contrast,
    Daylight,
    TomorrowDark,
    TomorrowLight,
    Walh(WalhTheme),
    CustomLight(u32),
    CustomDark(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cursor {
    #[default]
    Block,
    Bar,
    Underline,
}

impl Cursor {
    /// DECSCUSR belongs to the foreground program until it restores the
    /// terminal's default cursor.
    pub fn resolve(self, requested: mpx::vt::CursorShape) -> mpx::vt::CursorShape {
        use mpx::vt::CursorShape::*;
        match (requested, self) {
            (Default, Self::Bar) => SteadyBar,
            (Default, Self::Underline) => SteadyUnderline,
            (Default, Self::Block) => SteadyBlock,
            _ => requested,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NoticePosition {
    TopLeft,
    TopCenter,
    #[default]
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Notifications {
    pub attention: bool,
    pub system: bool,
    pub terminal: bool,
    pub previews: bool,
    pub badge: bool,
    pub sounds: bool,
    pub volume: u8,
    pub position: NoticePosition,
    pub priority: bool,
    pub tab_activity: bool,
    pub include_idle: bool,
    pub reports: bool,
    pub working: bool,
    pub blocked: bool,
    pub error: bool,
    pub done: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            attention: false,
            system: false,
            terminal: false,
            previews: false,
            badge: false,
            sounds: false,
            volume: 50,
            position: NoticePosition::default(),
            priority: true,
            tab_activity: true,
            include_idle: false,
            reports: true,
            working: true,
            blocked: true,
            error: true,
            done: true,
        }
    }
}

impl Notifications {
    pub fn enabled(self, p: mpx::rex::workspace::Progress) -> bool {
        use mpx::rex::workspace::Progress::*;
        match p {
            Working => self.working,
            Blocked | Paused => self.blocked,
            Error => self.error,
            Done => self.done,
            Idle => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub theme: Theme,
    #[serde(skip_serializing_if = "is_default")]
    pub variants: Variants,
    #[serde(skip_serializing_if = "is_default")]
    pub interface: Interface,
    #[serde(skip_serializing_if = "is_default")]
    pub notifications: Notifications,
    #[serde(skip_serializing_if = "is_default")]
    pub terminal: Terminal,
    pub cursor: Cursor,
    pub auto_balance: bool,
    pub focus_follows_mouse: bool,
    pub dim_inactive: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub all_hosts: bool,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            variants: Variants::default(),
            interface: Interface::default(),
            notifications: Notifications::default(),
            terminal: Terminal::default(),
            cursor: Cursor::default(),
            auto_balance: true,
            focus_follows_mouse: false,
            dim_inactive: true,
            all_hosts: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Variants {
    light: Theme,
    dark: Theme,
    extend_light: bool,
    extend_dark: bool,
}

impl Default for Variants {
    fn default() -> Self {
        Self {
            light: Theme::Daylight,
            dark: Theme::Graphite,
            extend_light: true,
            extend_dark: true,
        }
    }
}

impl Settings {
    pub fn read(path: &std::path::Path) -> Self {
        let mut saved: Self = preferences::read(path).unwrap_or_default();
        // Older files only stored one explicit theme. Switching to the
        // other appearance and back must still restore that preference.
        saved.select(saved.theme);
        saved
    }

    fn select(&mut self, theme: Theme) {
        self.theme = theme;
        match theme {
            Theme::System => (),
            _ if theme.light() => self.variants.light = theme,
            _ => self.variants.dark = theme,
        }
    }
    fn variant(self, dark: bool) -> Theme {
        if dark {
            match self.variants.dark {
                Theme::System => Theme::Graphite,
                theme if theme.light() => Theme::Graphite,
                theme => theme,
            }
        } else if self.variants.light.light() {
            self.variants.light
        } else {
            Theme::Daylight
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub base: u32,
    pub sidebar: u32,
    pub raised: u32,
    pub active: u32,
    pub line: u32,
    pub hover: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub danger: u32,
    pub warning: u32,
    pub ansi: [u32; 16],
}

const GRAPHITE: Palette = Palette {
    base: 0x111417,
    sidebar: 0x191d21,
    raised: 0x20252b,
    active: 0x273d3c,
    line: 0x353c44,
    hover: 0x2d333a,
    text: 0xe5e9eb,
    muted: 0xa5b0ba,
    accent: 0x77dfc0,
    danger: 0xff927f,
    warning: 0xf4bd74,
    ansi: [
        0x252a31, 0xff7978, 0x93d79b, 0xf4bd74, 0x75adf5, 0xc79ceb, 0x65cecf, 0xcbd1d7, 0x8793a0,
        0xff968b, 0xb1ec9e, 0xffda90, 0x9ccaff, 0xe0bcff, 0x89e8df, 0xffffff,
    ],
};

const PAPER: Palette = Palette {
    base: 0xfcfbf8,
    sidebar: 0xf1f0eb,
    raised: 0xffffff,
    active: 0xcbe9df,
    line: 0xc6cdcd,
    hover: 0xe0e6e4,
    text: 0x18282f,
    muted: 0x4e626a,
    accent: 0x00634e,
    danger: 0xac3427,
    warning: 0x915412,
    ansi: [
        0x18282f, 0xb22e2c, 0x236934, 0x81540f, 0x195fb2, 0x843d9d, 0x136474, 0xbdc6c7, 0x646f74,
        0xca3d33, 0x35783f, 0x936112, 0x246ac3, 0x9452ac, 0x107784, 0xffffff,
    ],
};

const MIDNIGHT: Palette = Palette {
    base: 0x0e1422,
    sidebar: 0x151e31,
    raised: 0x1c283d,
    active: 0x213959,
    line: 0x324867,
    hover: 0x293953,
    text: 0xe4eeff,
    muted: 0xa0b5d4,
    accent: 0x8ac5ff,
    danger: 0xff899e,
    warning: 0xffcb83,
    ansi: [
        0x212d45, 0xff899e, 0x88e0bc, 0xffcb83, 0x81b8ff, 0xc09dff, 0x74deee, 0xc6d6f1, 0x849abb,
        0xffa8b6, 0xabf4cd, 0xffdeab, 0xa1d2ff, 0xd7b8ff, 0x98f0fa, 0xf8fbff,
    ],
};

const DUSK: Palette = Palette {
    base: 0x201b26,
    sidebar: 0x29232f,
    raised: 0x312b39,
    active: 0x4b3544,
    line: 0x544659,
    hover: 0x403649,
    text: 0xf3e8df,
    muted: 0xc6afbf,
    accent: 0xffbd9e,
    danger: 0xff919b,
    warning: 0xffcd7b,
    ansi: [
        0x322c3c, 0xff858b, 0xadc995, 0xf5c77d, 0x9bbdf9, 0xe4a5dc, 0x8dd5ca, 0xebd6ca, 0xa48e9c,
        0xffa09c, 0xc6e6ba, 0xffdeb0, 0xb4d6fc, 0xffb8e9, 0xbcf1ed, 0xfff5ed,
    ],
};

const CONTRAST: Palette = Palette {
    base: 0x000000,
    sidebar: 0x101010,
    raised: 0x1a1a1a,
    active: 0x143e47,
    line: 0x858585,
    hover: 0x393939,
    text: 0xffffff,
    muted: 0xdddddd,
    accent: 0x63ffef,
    danger: 0xff9696,
    warning: 0xffe571,
    ansi: [
        0x000000, 0xff7979, 0x66ff80, 0xffff70, 0x89b6ff, 0xf494ff, 0x60f6f6, 0xeeeeee, 0xababad,
        0xffa7a7, 0xb0ffb0, 0xffffaf, 0xadceff, 0xffc2ff, 0xbaffff, 0xffffff,
    ],
};

const DAYLIGHT: Palette = Palette {
    base: 0xffffff,
    sidebar: 0xf5f5f7,
    raised: 0xffffff,
    active: 0xd9e9ff,
    text: 0x222327,
    accent: 0x0759c6,
    muted: 0x5c6068,
    hover: 0xe8e9ed,
    line: 0xd7d8de,
    ..PAPER
};

const TOMORROW_DARK: Palette = Palette {
    base: 0x1d1f21,
    text: 0xc5c8c6,
    sidebar: 0x252729,
    raised: 0x2c2e30,
    hover: 0x333537,
    active: 0x3d4041,
    line: 0x444648,
    muted: 0xb0b4b4,
    accent: 0x98bbda,
    danger: 0xff9999,
    warning: 0xf0c674,
    ansi: [
        0x141618, 0xcc6666, 0xb5bd68, 0xf0c674, 0x81a2be, 0xb294bb, 0x8abeb7, 0xc5c8c6, 0x57595a,
        0xeb7c7c, 0xced77d, 0xffe0a7, 0x98bbda, 0xccacd6, 0xa1d8d1, 0xdfe2e0,
    ],
};

const TOMORROW_LIGHT: Palette = Palette {
    base: 0xffffff,
    text: 0x4d4d4c,
    sidebar: 0xf6f6f6,
    raised: 0xefefef,
    hover: 0xe8e8e8,
    active: 0xd5d5d5,
    line: 0xd6d6d6,
    muted: 0x565655,
    accent: 0x214d82,
    danger: 0xa00012,
    warning: 0x745800,
    ansi: [
        0xf0f0f0, 0xc82829, 0x718c00, 0xb58d00, 0x4271ae, 0x8959a8, 0x3e999f, 0x4d4d4c, 0xb7b7b7,
        0xa90012, 0x5c7300, 0x987600, 0x21599d, 0x753c96, 0x008289, 0x333332,
    ],
};

impl Theme {
    fn light(self) -> bool {
        match self {
            Self::Walh(theme) => theme.light(),
            _ => matches!(
                self,
                Self::Paper | Self::Daylight | Self::TomorrowLight | Self::CustomLight(_)
            ),
        }
    }

    pub fn palette(self, dark: bool) -> &'static Palette {
        match self {
            Self::System if !dark => &DAYLIGHT,
            Self::System | Self::Graphite => &GRAPHITE,
            Self::Paper | Self::CustomLight(_) => &PAPER,
            Self::CustomDark(_) => &GRAPHITE,
            Self::Daylight => &DAYLIGHT,
            Self::Midnight => &MIDNIGHT,
            Self::Dusk => &DUSK,
            Self::Contrast => &CONTRAST,
            Self::TomorrowDark => &TOMORROW_DARK,
            Self::TomorrowLight => &TOMORROW_LIGHT,
            Self::Walh(theme) => theme.palette(),
        }
    }
}

impl Default for Palette {
    fn default() -> Self {
        GRAPHITE
    }
}

// Device preferences are shared. A shell-driven palette belongs only to
// the window containing that pane, including its menus and dialogs.
#[derive(Clone, Copy)]
struct WindowPalette(Memo<Option<Palette>>);

pub(crate) fn watch_window(ui: Ui) {
    let enabled = computed(move || {
        ui.settings.with(|s| s.interface.tint)
            && terminal_colors(|colors| colors.follow_shell)
            && ui.connected()
            && ui.board.with(|b| b.focused().is_some())
    });
    provide_context(WindowPalette(computed(move || {
        if enabled.get() {
            ui.pane_colors.with(PaneColors::palette)
        } else {
            None
        }
    })));
}

pub(crate) fn current() -> Palette {
    use_context::<WindowPalette>()
        .and_then(|p| p.0.get())
        .unwrap_or_else(|| global::<Palette>().get())
}

pub(crate) fn terminal_colors<T>(read: impl FnOnce(&TerminalColors) -> T) -> T {
    global::<TerminalColors>().with(read)
}

pub(crate) fn watch(settings: Signal<Settings>, library: Signal<Library>) {
    let preview = picker::preview();
    let mode = computed(move || {
        preview.with(|entry| {
            entry
                .as_ref()
                .map_or_else(|| settings.with(|s| s.theme), |e| e.theme)
        })
    });
    effect(move || {
        set_color_scheme(match mode.get() {
            Theme::System => Appearance::System,
            theme if theme.light() => Appearance::Light,
            _ => Appearance::Dark,
        });
    });
    let selected = computed(move || {
        let mode = mode.get();
        let settings = settings.get();
        let follow_shell = mode == Theme::System;
        let theme = if follow_shell {
            settings.variant(dark())
        } else {
            mode
        };
        let custom = preview
            .with(|entry| entry.as_ref()?.custom.as_ref().map(|s| s.palette.clone()))
            .or_else(|| library.with(|l| l.get(theme).cloned()));
        let colors = TerminalColors {
            theme,
            follow_shell,
            custom,
            extended: if theme.light() {
                settings.variants.extend_light
            } else {
                settings.variants.extend_dark
            },
            rendering: settings.terminal.rendering,
        };
        (colors, settings.interface.tint)
    });
    effect(move || {
        let (colors, tint) = selected.get();
        global::<Palette>().set(colors.interface(tint));
        global::<TerminalColors>().set(colors);
    });
    watch_tokens();
}

fn watch_tokens() {
    // Supply the same defaults to NSH's text inputs, selection and inverse
    // video. Reading the palette here also tracks the system appearance.
    let original = untracked(|| nsh_core::element::tokens().as_ref().clone());
    effect(move || {
        let p = global::<Palette>().get();
        let mut tokens = original.clone();
        for (key, color) in [
            ("background", terminal_colors(|colors| colors.background())),
            ("foreground", terminal_colors(|colors| colors.foreground())),
            ("muted", p.sidebar),
            ("muted-foreground", p.muted),
            ("ring", p.accent),
            ("accent", p.active),
            ("popover", p.raised),
            ("popover-foreground", p.text),
            ("primary-active", p.accent),
            ("border", p.line),
            ("primary", p.accent),
            ("primary-foreground", p.base),
        ] {
            tokens.set_color(key, rgb(color).into());
        }
        set_tokens(tokens);
    });
}

pub(crate) fn switch_mode(ui: Ui) {
    let current_dark = dark();
    change(ui, |s| {
        let light = match s.theme {
            Theme::System => !current_dark,
            theme => theme.light(),
        };
        s.theme = s.variant(light);
    });
}

pub(crate) fn change(ui: Ui, edit: impl FnOnce(&mut Settings)) {
    let mut next = ui.settings.get_untracked();
    edit(&mut next);
    if let Err(err) = ui
        .options
        .with(|o| preferences::save(&o.font_path.with_file_name("appearance.json"), &next))
    {
        ui.error.set(format!(
            "Changed for this run only. Could not save appearance ({err})."
        ));
    }
    ui.sender.with_untracked(|sender| {
        if let Some(sender) = sender {
            sender.set_split_balance(next.auto_balance);
        }
    });
    ui.settings.set(next);
}

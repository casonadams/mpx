//! A workspace color scheme is a local fallback. An application's explicit
//! RGB colors and the terminal host's OSC overrides always take precedence.
use crate::{preferences, state::Ui};
use nsh_core::{
    element::{dark, global, set_tokens},
    prelude::*,
};
use serde::{Deserialize, Serialize};

mod dialog;
pub(crate) use dialog::dialog;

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

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub theme: Theme,
    pub cursor: Cursor,
    pub auto_balance: bool,
    pub focus_follows_mouse: bool,
    pub dim_inactive: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            cursor: Cursor::default(),
            auto_balance: true,
            focus_follows_mouse: false,
            dim_inactive: false,
        }
    }
}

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

impl Theme {
    pub fn palette(self, dark: bool) -> &'static Palette {
        match self {
            Self::System if !dark => &PAPER,
            Self::System | Self::Graphite => &GRAPHITE,
            Self::Paper => &PAPER,
            Self::Midnight => &MIDNIGHT,
            Self::Dusk => &DUSK,
            Self::Contrast => &CONTRAST,
        }
    }
}

pub(crate) fn current() -> &'static Palette {
    global::<Theme>().get().palette(dark())
}

pub(crate) fn watch(settings: Signal<Settings>) {
    let selected = computed(move || settings.with(|s| s.theme));
    effect(move || {
        let name = selected.get();
        global::<Theme>().set(name);
        set_color_scheme(match name {
            Theme::System => Appearance::System,
            Theme::Paper => Appearance::Light,
            _ => Appearance::Dark,
        });
    });
    // Supply the same defaults to NSH's text inputs, selection and inverse
    // video. Reading the palette here also tracks the system appearance.
    let original = untracked(|| nsh_core::element::tokens().as_ref().clone());
    effect(move || {
        let p = current();
        let mut tokens = original.clone();
        for (key, color) in [
            ("background", p.base),
            ("foreground", p.text),
            ("muted-foreground", p.muted),
            ("border", p.line),
            ("primary", p.accent),
            ("primary-foreground", p.base),
        ] {
            tokens.set_color(key, rgb(color).into());
        }
        set_tokens(tokens);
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
            "Changed for this window only. Could not save appearance ({err})."
        ));
    }
    ui.settings.set(next);
}

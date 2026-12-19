//! Parse just the palette from a user-picked file. Paths, commands,
//! includes and other terminal configuration never enter the workspace.
use super::{Palette, Theme};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

mod walh;

pub const LIMIT: usize = 256 * 1024;
const MAX_THEMES: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    pub foreground: u32,
    pub background: u32,
    pub cursor: Option<u32>,
    pub selection: Option<u32>,
    pub(super) colors: BTreeMap<u8, u32>,
}

impl Imported {
    pub fn slot(&self, index: u8) -> Option<u32> {
        self.colors.get(&index).copied()
    }

    pub fn dark(&self) -> bool {
        luminance(self.background) < luminance(self.foreground)
    }

    pub(super) fn valid(&self) -> bool {
        let a = luminance(self.background) + 0.05;
        let b = luminance(self.foreground) + 0.05;
        self.foreground <= 0xffffff
            && self.background <= 0xffffff
            && self
                .colors
                .values()
                .chain(self.cursor.iter())
                .chain(self.selection.iter())
                .all(|v| *v <= 0xffffff)
            && a.max(b) / a.min(b) >= 2.
    }

    pub fn parse(input: &[u8]) -> Result<Self, &'static str> {
        if input.len() > LIMIT {
            return Err("Themes must be 256 KiB or smaller.");
        }
        let trimmed = input
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(input)
            .trim_ascii_start();
        let colors = if trimmed.starts_with(b"<") || trimmed.starts_with(b"bplist") {
            iterm(trimmed)?
        } else {
            ghostty(trimmed)?
        };
        Self::from_colors(colors)
    }

    fn from_colors(mut colors: Colors) -> Result<Self, &'static str> {
        let imported = Self {
            foreground: colors
                .remove("foreground")
                .ok_or("Missing foreground color.")?,
            background: colors
                .remove("background")
                .ok_or("Missing background color.")?,
            cursor: colors.remove("cursor-color"),
            selection: colors.remove("selection-background"),
            colors: colors
                .into_iter()
                .filter_map(|(slot, value)| Some((slot.parse().ok()?, value)))
                .collect(),
        };
        if !imported.valid() {
            return Err("The foreground and background are too similar to read.");
        }
        Ok(imported)
    }
}

pub(super) fn luminance(color: u32) -> f64 {
    static LEVELS: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    let table = LEVELS.get_or_init(|| {
        std::array::from_fn(|n| {
            let s = n as f64 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [_, r, g, b] = color.to_be_bytes().map(|v| table[usize::from(v)]);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

type Colors = BTreeMap<String, u32>;

fn rgb(value: &str) -> Result<u32, &'static str> {
    let value = value.trim();
    let digits = value.strip_prefix('#').unwrap_or(value);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Use six-digit RGB colors.");
    }
    u32::from_str_radix(digits, 16).map_err(|_| "Invalid RGB color.")
}

fn ghostty(bytes: &[u8]) -> Result<Colors, &'static str> {
    let mut colors = Colors::new();
    for line in std::str::from_utf8(bytes)
        .map_err(|_| "Choose a Ghostty or iTerm color scheme.")?
        .lines()
    {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let (key, value) = match key.trim() {
            "palette" => {
                let (slot, rgb) = value
                    .split_once('=')
                    .ok_or("Expected a palette index and color.")?;
                let index = slot
                    .trim()
                    .parse::<u8>()
                    .map_err(|_| "Palette entries range from 0 to 255.")?;
                (index.to_string(), rgb)
            }
            "foreground" | "background" | "cursor-color" | "selection-background" => {
                (key.trim().into(), value)
            }
            _ => continue,
        };
        colors.insert(key, rgb(value)?);
    }
    Ok(colors)
}

fn iterm(bytes: &[u8]) -> Result<Colors, &'static str> {
    #[derive(Deserialize)]
    struct Rgb {
        #[serde(rename = "Red Component")]
        red: f64,
        #[serde(rename = "Green Component")]
        green: f64,
        #[serde(rename = "Blue Component")]
        blue: f64,
    }
    let entries: BTreeMap<String, Rgb> =
        plist::from_bytes(bytes).map_err(|_| "This file is not an iTerm color scheme.")?;
    let mut colors = Colors::new();
    for (name, rgb) in entries {
        let key = match name.as_str() {
            "Foreground Color" => "foreground".into(),
            "Background Color" => "background".into(),
            "Cursor Color" => "cursor-color".into(),
            "Selection Color" => "selection-background".into(),
            _ => {
                let Some(slot) = name
                    .strip_prefix("Ansi ")
                    .and_then(|s| s.strip_suffix(" Color"))
                else {
                    continue;
                };
                slot.parse::<u8>()
                    .map_err(|_| "Invalid iTerm palette index.")?
                    .to_string()
            }
        };
        let mut color = 0;
        for v in [rgb.red, rgb.green, rgb.blue] {
            if !(0.0..=1.0).contains(&v) {
                return Err("Invalid iTerm color component.");
            }
            color = (color << 8) | (v * 255.).round() as u32;
        }
        colors.insert(key, color);
    }
    Ok(colors)
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub id: u32,
    pub name: String,
    pub palette: Imported,
}

impl Saved {
    /// Start from the effective terminal colors, including any extended
    /// entries from an imported theme. Never mutate a built-in palette.
    pub fn from_current(colors: &TerminalColors) -> Self {
        let base = colors.theme.palette(false);
        Self {
            id: 0,
            name: String::new(),
            palette: colors.custom.clone().unwrap_or_else(|| Imported {
                foreground: colors.foreground(),
                background: base.base,
                cursor: Some(colors.cursor(base)),
                selection: Some(colors.selection().unwrap_or(base.accent)),
                colors: (0..=u8::MAX)
                    .filter_map(|i| colors.slot(i).map(|color| (i, color)))
                    .collect(),
            }),
        }
    }

    pub fn theme(&self) -> Theme {
        if self.palette.dark() {
            Theme::CustomDark(self.id)
        } else {
            Theme::CustomLight(self.id)
        }
    }

    pub fn read(path: &Path) -> Result<Vec<Self>, String> {
        let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > LIMIT as u64 {
            return Err("Pick a regular file up to 256 KiB.".into());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|f| f.take(LIMIT as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() > LIMIT {
            return Err("Themes must be 256 KiB or smaller.".into());
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
        {
            return Ok(walh::parse(&bytes, name)?);
        }
        Ok(vec![Self::imported(name, Imported::parse(&bytes)?)])
    }

    fn imported(name: &str, palette: Imported) -> Self {
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(48)
            .collect();
        Self {
            id: 0,
            name: if name.is_empty() {
                "Imported theme".into()
            } else {
                name
            },
            palette,
        }
    }
}

#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub(crate) struct Library {
    next: u32,
    pub custom: Vec<Saved>,
}

impl Library {
    pub fn load(path: &Path) -> Self {
        crate::preferences::read_limit::<Self>(path, 512 * 1024)
            .filter(|lib| {
                lib.custom.len() <= MAX_THEMES
                    && lib.custom.iter().all(|t| {
                        t.id > 0
                            && t.id <= lib.next
                            && t.name.len() <= 192
                            && !t.name.contains(char::is_control)
                            && t.palette.valid()
                    })
            })
            .unwrap_or_default()
    }
    pub fn add(&mut self, saved: Saved) -> Result<Theme, &'static str> {
        if let Some(same) = self.custom.iter().find(|t| t.palette == saved.palette) {
            return Ok(same.theme());
        }
        self.insert(saved)
    }

    /// Editing one window's draft must not overwrite another window's save.
    /// A deliberate copy can have the same colors as its source.
    pub fn edit(&mut self, original: &Saved, mut saved: Saved) -> Result<Theme, &'static str> {
        saved.name = saved.name.trim().to_string();
        if !crate::controls::displayable_path(&saved.name) || saved.name.chars().count() > 48 {
            return Err("Enter a theme name of up to 48 characters.");
        }
        if !saved.palette.valid() {
            return Err("Choose more contrast between text and background.");
        }
        if self
            .custom
            .iter()
            .any(|t| t.id != saved.id && t.name.eq_ignore_ascii_case(&saved.name))
        {
            return Err("Choose a different name for this theme.");
        }
        if saved.id == 0 {
            return self.insert(saved);
        }
        let entry = self
            .custom
            .iter_mut()
            .find(|t| t.id == saved.id && *t == original)
            .ok_or("This theme changed. Reopen it or save a copy.")?;
        let choice = saved.theme();
        *entry = saved;
        Ok(choice)
    }

    fn insert(&mut self, mut saved: Saved) -> Result<Theme, &'static str> {
        let msg = "Remove a custom theme before adding another.";
        if self.custom.len() >= MAX_THEMES {
            return Err(msg);
        }
        self.next = self.next.checked_add(1).ok_or(msg)?;
        saved.id = self.next;
        let theme = saved.theme();
        self.custom.push(saved);
        Ok(theme)
    }
    pub fn get(&self, theme: Theme) -> Option<&Imported> {
        self.custom
            .iter()
            .find(|t| t.theme() == theme)
            .map(|t| &t.palette)
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct TerminalColors {
    pub rendering: super::Rendering,
    pub custom: Option<Imported>,
    pub extended: bool,
    pub theme: Theme,
    /// In System mode, the pane can supply its own default colors.
    pub follow_shell: bool,
}

impl TerminalColors {
    pub fn slot(&self, slot: u8) -> Option<u32> {
        if (slot < 16 || self.extended)
            && let Some(color) = self.custom.as_ref().and_then(|p| p.slot(slot))
        {
            return Some(color);
        }
        if let Theme::Walh(theme) = self.theme
            && (slot < 16 || self.extended)
        {
            return Some(theme.slot(slot));
        }
        if slot >= 16 && self.extended {
            let colors = match self.theme {
                Theme::TomorrowDark => Some(&super::walh::TOMORROW_DARK),
                Theme::TomorrowLight => Some(&super::walh::TOMORROW_LIGHT),
                _ => None,
            };
            if let Some(colors) = colors {
                return Some(colors[usize::from(slot - 16)]);
            }
        }
        self.theme
            .palette(false)
            .ansi
            .get(usize::from(slot))
            .copied()
    }

    pub fn background(&self) -> u32 {
        self.custom
            .as_ref()
            .map_or_else(|| self.theme.palette(false).base, |p| p.background)
    }
    pub fn cursor(&self, palette: &Palette) -> u32 {
        match self.theme {
            Theme::TomorrowDark | Theme::TomorrowLight => palette.ansi[15],
            Theme::Walh(theme) if self.custom.is_none() => theme.slot(15),
            _ => self
                .custom
                .as_ref()
                .and_then(|p| p.cursor)
                .unwrap_or(palette.accent),
        }
    }

    pub fn selection(&self) -> Option<u32> {
        match self.theme {
            Theme::TomorrowDark | Theme::TomorrowLight => Some(self.theme.palette(false).active),
            Theme::Walh(theme) if self.custom.is_none() => Some(theme.selection()),
            _ => self.custom.as_ref().and_then(|p| p.selection),
        }
    }
}

use nsh_core::{element::ImageSrc, prelude::*};

use crate::theme::{Palette, current};

pub type Tone = fn(&Palette) -> u32;
pub fn list_keys(vim: bool) -> impl Iterator<Item = (&'static str, isize)> {
    [("up", -1), ("down", 1)].into_iter().chain(
        [("ctrl+k", -1), ("ctrl+j", 1)]
            .into_iter()
            .filter(move |_| vim),
    )
}
pub const BASE: Tone = |p| p.base;
pub const SIDEBAR: Tone = |p| p.sidebar;
pub const RAISED: Tone = |p| p.raised;
pub const ACTIVE: Tone = |p| p.active;
pub const LINE: Tone = |p| p.line;
pub const HOVER: Tone = |p| p.hover;
pub const TEXT: Tone = |p| p.text;
pub const MUTED: Tone = |p| p.muted;
pub const ACCENT: Tone = |p| p.accent;
pub const DANGER: Tone = |p| p.danger;
pub const WARNING: Tone = |p| p.warning;

pub fn ink(tone: Tone) -> Rgba {
    rgb(tone(&current()))
}

pub fn paint(tone: Tone) -> impl Fn() -> Rgba {
    move || ink(tone)
}

pub fn popup(menu: Vec<nsh_core::element::desktop::MenuItem>, at: Option<&ContextMenuEvent>) {
    use nsh_core::element::desktop;
    drop(match at {
        Some(event) => desktop::popup_menu_at(menu, event.page_position),
        None => desktop::popup_menu(menu),
    });
}

pub fn icon(key: &'static str, tone: Tone, side: f32) -> impl IntoElement {
    let path = match key {
        "Up" => "M6 15l6-6 6 6",
        "Copy" => "M8 8h12v13H8zM4 16H3V3h12v1",
        "Mute" => "M4 9h4l5-4v14l-5-4H4zM17 9l5 6M22 9l-5 6",
        "Activity" => "M2 12h5l3-8 4 16 3-8h5",
        "Settings" => {
            "M12 3a9 9 0 1 0 0 18 9 9 0 1 0 0-18M12 9a3 3 0 1 0 0 6 3 3 0 1 0 0-6M12 3v2M12 19v2M3 12h2M19 12h2M6 6l1 1M17 17l1 1M6 18l1-1M17 7l1-1"
        }
        "Command" => "M8 8H5a3 3 0 1 1 3-3v14a3 3 0 1 1-3-3h14a3 3 0 1 1-3 3V5a3 3 0 1 1 3 3H8",
        "AddHost" => "M12 16H3V4H20V11M9 16v4M6 20h6M18 13v8M14 17h8",
        "Folder" => "M3 6h7l2 2h9v12H3zM3 10h18",
        "File" => "M6 3h8l5 5v13H6zM14 3v6h5",
        "Float" => "M11 17H4V4h13v4M9 11h12v10H9z",
        "Right" => "M9 6l6 6-6 6",
        "Plus" => "M12 5v14M5 12h14",
        "Minus" => "M5 12h14",
        "Theme" => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 3v18M12 8h7M12 12h9M12 16h7",
        "Font" => "M3 5h18M3 5v4M21 5v4M12 5v15M8 20h8",
        "Phone" => "M7 2h10q2 0 2 2v16q0 2-2 2H7q-2 0-2-2V4q0-2 2-2M10 18h4",
        "Check" => "M5 12l5 5L20 6",
        "Close" => "M6 6l12 12M6 18L18 6",
        "Search" => "M17 10a7 7 0 1 1-14 0a7 7 0 1 1 14 0M15 15l6 6",
        "Window" => "M4 4h16v16H4zM4 9h16M9 4v5",
        "Move" => "M12 2v20M8 6l4-4 4 4M8 18l4 4 4-4M2 12h20M6 8l-4 4 4 4M18 8l4 4-4 4",
        "Resize" => "M5 20L20 5M12 20l8-8M19 20l1-1",
        "Terminal" => "M5 6l6 6-6 6M12 18h7",
        "Editor" => "M8 6l-6 6 6 6M16 6l6 6-6 6M14 3l-4 18",
        "Branch" => {
            "M6 7v10M6 17c0-7 12-3 12-10M4 5a2 2 0 1 0 4 0 2 2 0 1 0-4 0M16 5a2 2 0 1 0 4 0 2 2 0 1 0-4 0M4 19a2 2 0 1 0 4 0 2 2 0 1 0-4 0"
        }
        "Package" => "M12 2l9 5v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10M8 5l9 5",
        "Output" => "M5 5h14M5 10h10M5 15h14M5 20h7",
        "Run" => "M7 4l13 8-13 8z",
        "Chat" => "M3 6q0-3 3-3h12q3 0 3 3v9q0 3-3 3h-8l-5 4v-4q-2 0-2-3zM8 9h8M8 13h5",
        "Host" => "M4 4h16v6H4zM4 14h16v6H4zM7 7h1M7 17h1",
        "Computer" => "M3 4h18v13H3zM12 17v3M8 20h8",
        "SplitH" => "M3 4h18v16H3zM12 4v16",
        "SplitV" => "M3 4h18v16H3zM3 12h18",
        "Sidebar" => "M3 4h18v16H3zM9 4v16",
        "Zoom" => "M4 10V4h6M14 4h6v6M20 14v6h-6M10 20H4v-6",
        "Restore" => "M10 4v6H4M20 10h-6V4M14 20v-6h6M4 14h6v6",
        "Edit" => "M5 14L16 3l5 5-11 11-6 1zM14 5l5 5",
        "Refresh" => "M4 10a8 8 0 0 1 14-3l2 3M20 4v6h-6M20 14a8 8 0 0 1-14 3l-2-3M4 20v-6h6",
        "More" => "M5 12h.5M12 12h.5M19 12h.5",
        "Arrow" => "M5 12h14M13 6l6 6-6 6",
        _ => "M6 10l6 6 6-6",
    };
    svg(move || {
        let color = tone(&current());
        let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#{color:06x}" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"##
    );
    ImageSrc::svg_markup(&data)
    }).w(px(side)).h(px(side))
}

/// Visual hints come only from the name already displayed. Never open
/// background terminals or inspect a host's process list to pick an icon.
pub fn program(
    name: &str,
    tile: bool,
    active: bool,
    settings: crate::theme::Interface,
) -> impl IntoElement + use<> {
    use crate::theme::{IconColor, ShellIcon};
    let word = name.split_whitespace().next().unwrap_or_default();
    let command = word
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (glyph, color): (&str, Tone) = match command.as_str() {
        "vim" | "nvim" | "neovim" | "vi" | "editor" | "hx" | "emacs" | "helix" => {
            ("Editor", |p| p.ansi[4])
        }
        "git" | "lazygit" | "tig" | "jj" => ("Branch", |p| p.ansi[2]),
        "build" | "cargo" | "make" | "docker" | "podman" | "release" => ("Package", |p| p.ansi[3]),
        "log" | "logs" | "tail" | "journalctl" => ("Output", |p| p.ansi[6]),
        "test" | "tests" | "run" | "vite" | "npm" | "pnpm" | "yarn" => ("Run", |p| p.ansi[5]),
        "codex" | "claude" | "gemini" | "opencode" => ("Chat", |p| p.ansi[1]),
        "ssh" | "k9s" | "kubectl" | "kubernetes" => ("Host", |p| p.ansi[4]),
        "htop" | "btop" | "top" | "monitor" | "metrics" => ("Activity", |p| p.ansi[2]),
        _ => (
            "Terminal",
            match settings.shell_icon {
                ShellIcon::Default => MUTED,
                ShellIcon::Theme => |p| p.ansi[6],
                ShellIcon::Accent => ACCENT,
            },
        ),
    };
    let color = match settings.icon_color {
        IconColor::Always => color,
        IconColor::ActivePanes if active => color,
        IconColor::ActiveTabs if active || !tile => color,
        _ => MUTED,
    };
    if tile {
        view()
            .w(px(19.))
            .h(px(19.))
            .rounded(px(5.))
            .items_center()
            .justify_center()
            .bg(move || ink(color).alpha(0.13))
            .child(icon(glyph, color, 15.))
            .into_element()
    } else {
        icon(glyph, color, 14.).into_element()
    }
}

pub fn action(
    key: &'static str,
    label: &'static str,
    run: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .w(px(30.))
        .h(px(30.))
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .label(label)
        .tooltip(text(label).text_size(px(12.)))
        .hover(|s| s.bg(paint(HOVER)))
        .active(|s| s.opacity(0.64))
        .cursor_pointer()
        .on_press(run)
        .child(icon(key, MUTED, 17.))
}

pub fn button(label: impl Into<String>, accent: bool, run: impl Fn() + 'static) -> View {
    view()
        .h(px(34.))
        .px(px(14.))
        .justify_center()
        .items_center()
        .bg(paint(if accent { ACCENT } else { HOVER }))
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|s| s.opacity(0.86))
        .active(|s| s.opacity(0.7))
        .disabled_style(|s| s.opacity(0.4))
        .on_press(run)
        .child(
            text(label.into())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.))
                .text_color(paint(if accent { BASE } else { TEXT })),
        )
}

/// A displayed path must fit in the dialog and preserve its reading order.
pub fn displayable_path(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 4096 && !s.chars().any(|c| {
        c.is_control() || matches!(
            c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
    })
}

/// Keep enough of the path to distinguish nearby projects. The absolute
/// path stays available on hover, even when a narrow header truncates it.
pub fn directory(
    ui: crate::state::Ui,
    compact: bool,
    pane: impl Fn() -> Option<String> + 'static,
) -> impl IntoElement {
    let path = computed(move || {
        if !ui.settings.with(|s| s.interface.show_directory) || !ui.connected() {
            return None;
        }
        let id = pane()?;
        ui.board.with(|b| {
            let p = &b.foreground.get(&id)?.directory;
            (!p.is_empty()).then(|| p.clone())
        })
    });
    dynamic(move || {
        let Some(value) = path.get() else {
            return view().absolute();
        };
        let short = value
            .rmatch_indices('/')
            .nth(usize::from(!compact))
            .filter(|(i, _)| *i > 0)
            .map_or_else(|| value.clone(), |(i, _)| format!("…{}", &value[i..]));
        view()
            .max_w(relative(0.5))
            .min_w(px(0.))
            .flex_shrink(3.)
            .tooltip(text(value).text_size(px(12.)))
            .child(
                text(short)
                    .text_size(px(12.))
                    .text_color(paint(MUTED))
                    .number_of_lines(1),
            )
    })
}

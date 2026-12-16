use nsh_core::{element::ImageSrc, prelude::*};

use crate::theme::{Palette, current};

pub type Tone = fn(&Palette) -> u32;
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
    rgb(tone(current()))
}

pub fn paint(tone: Tone) -> impl Fn() -> Rgba {
    move || ink(tone)
}

pub fn icon(key: &'static str, tone: Tone, side: f32) -> impl IntoElement {
    let path = match key {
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
        let color = tone(current());
        let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#{color:06x}" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"##
    );
    ImageSrc::svg_markup(&data)
    }).w(px(side)).h(px(side))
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

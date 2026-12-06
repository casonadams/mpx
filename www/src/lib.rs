mod terminal;

use nsh_base::{LinkElement, link, theme};
use nsh_core::{WebElement, prelude::*};

const GITHUB: &str = "https://github.com/casonadams/mpx";
const DOCS: &str = "/mpx/docs.html";
const INSTALL: &str = "https://github.com/casonadams/mpx/blob/main/docs/INSTALL.md";
const RELEASES: &str = "https://github.com/casonadams/mpx/releases/latest";
const MONO: &str = "ui-monospace, Menlo, Consolas, monospace";

#[native_module("mpx-www/app")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let docs = signal(None);
    spawn(async move {
        // NSH's system links only open URLs with a scheme.
        if let Some(url) = app_url().await
            && let Some((scheme, rest)) = url.split_once("://")
            && let Some((authority, _)) = rest.split_once('/')
        {
            docs.set(Some(format!("{scheme}://{authority}{DOCS}").into()));
        }
    });
    scroll().flex_1().bg(move || theme().background).child(
        container()
            .child(header(docs))
            .child(
                view()
                    .web_element(WebElement::Main)
                    .gap_10()
                    .py_8()
                    .child(hero(docs))
                    .child(features())
                    .child(install()),
            )
            .child(footer()),
    )
}

fn container() -> View {
    view().w_full().max_w(px(1120.0)).self_center().px(move || {
        if window().width.0 < 640.0 {
            px(20.0)
        } else {
            px(36.0)
        }
    })
}

fn header(docs: Signal<Option<SharedString>>) -> impl IntoElement {
    view()
        .web_element(WebElement::Header)
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .py_4()
        .border_b_1()
        .border_color(move || theme().border)
        .child(
            text("mpx")
                .font_family(MONO)
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .text_color(move || theme().primary),
        )
        .child(
            view()
                .web_element(WebElement::Nav)
                .flex_row()
                .gap_2()
                .child(action("Docs", link().href(docs), false))
                .child(action("GitHub", link().href(GITHUB), false)),
        )
}

fn hero(docs: Signal<Option<SharedString>>) -> impl IntoElement {
    view()
        .flex_row()
        .flex_wrap()
        .gap_8()
        .child(
            view()
                .flex_1()
                .min_w(px(260.0))
                .gap_5()
                .justify_center()
                .child(text("RUST / LOCAL IPC / APACHE-2.0").font_family(MONO).text_xs().letter_spacing(px(1.0)).text_color(move || theme().primary))
                .child(heading("A terminal multiplexer for panes and background tasks", 1))
                .child(muted("Split your terminal with familiar tmux keys. Run builds, watchers, and other jobs in the background, and stream their output from scripts.").text_lg())
                .child(view().flex_row().flex_wrap().gap_2().child(action("Install mpx", link().href(INSTALL), true)).child(action("Read the docs", link().href(docs), false))),
        )
        .child(terminal::demo())
}

fn features() -> impl IntoElement {
    view()
        .gap_4()
        .child(heading("Inside an mpx session", 2))
        .child(view().flex_row().flex_wrap().gap_3().children([
            ("Familiar controls", "Use a tmux-style prefix to split, zoom, or detach. Search scrollback in vi copy mode, or find commands with Ctrl-Space."),
            ("Scriptable processes", "Run a command in a PTY or with piped I/O. Send input, follow logs, or wait for exit, quiet output, or a text match."),
            ("Session recovery", "Restore windows, splits, working directories, and recent pane output. Configured resume rules can restart supported tools; the original processes do not survive a reboot."),
        ].into_iter().map(|(title, description)| {
            card().flex_1().min_w(px(230.0)).child(heading(title, 3)).child(muted(description))
        })))
}

fn install() -> impl IntoElement {
    card()
        .gap_3()
        .child(heading("Install mpx", 2))
        .child(muted("Available on macOS, Linux, and Windows. The daemon and clients communicate locally over Unix sockets or Windows named pipes."))
        .child(text("brew install casonadams/tap/mpx").text_sm().font_family(MONO).text_color(move || theme().foreground))
        .child(view().flex_row().flex_wrap().gap_2().child(action("Installation guide", link().href(INSTALL), true)).child(action("Download a release", link().href(RELEASES), false)))
}

fn footer() -> impl IntoElement {
    view()
        .web_element(WebElement::Footer)
        .py_4()
        .border_t_1()
        .border_color(move || theme().border)
        .child(muted("mpx / Open source under Apache-2.0").text_sm())
}

fn action(label: &'static str, link: LinkElement, primary: bool) -> impl IntoElement {
    link.px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(move || {
            if primary {
                theme().primary
            } else {
                theme().border
            }
        })
        .bg(move || {
            if primary {
                theme().primary
            } else {
                theme().card
            }
        })
        .hover(|s| s.opacity(0.88))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .child(
            text(label)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if primary {
                        theme().primary_foreground
                    } else {
                        theme().foreground
                    }
                }),
        )
}

fn heading(label: &'static str, level: u32) -> Text {
    text(label)
        .role(AccessibilityRole::Header)
        .accessibility_level(level)
        .font_weight(FontWeight::BOLD)
        .text_size(move || {
            px(match level {
                1 if window().width.0 < 640.0 => 36.0,
                1 => 52.0,
                2 => 27.0,
                _ => 18.0,
            })
        })
        .text_color(move || theme().foreground)
}

fn muted(label: &'static str) -> Text {
    text(label).text_color(move || theme().muted_foreground)
}

fn card() -> View {
    view()
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
        .rounded_lg()
        .p_4()
        .gap_2()
}

//! Session rows share a stable mouse, keyboard and number-key target.
//! The all-host view owns discovery and groups results in arrival order.
use super::*;
use crate::commands::{self, Overrides};
use nsh_core::keymap::{Keystroke, OverFocused, When};

fn shortcut(key: &str, run: impl Fn() + 'static) {
    on_key_with(
        key,
        KeyOptions {
            when: When::Always,
            over_focused: OverFocused::Always,
            ..Default::default()
        },
        move |_| run(),
    );
}

pub(super) fn numbers(choices: Memo<Vec<Choice>>, choose: impl Fn(Choice) + Copy + 'static) {
    for n in 1..=9 {
        shortcut(&commands::number_key(n), move || {
            if let Some(row) = choices.with_untracked(|rows| rows.get(n - 1).cloned()) {
                choose(row)
            }
        })
    }
}

fn heading(host: String) -> impl IntoElement {
    view()
        .h(px(25.))
        .px(px(9.))
        .items_center()
        .flex_row()
        .gap(px(9.))
        .child(icon(
            if host == "Local" { "Computer" } else { "Host" },
            MUTED,
            14.,
        ))
        .child(
            text(host)
                .text_color(paint(MUTED))
                .text_size(px(12.))
                .number_of_lines(1)
                .flex_1(),
        )
}

pub(super) fn row(
    ui: Ui,
    choices: Memo<Vec<Choice>>,
    item: ReadSignal<Choice>,
    i: ReadSignal<usize>,
    selected: Signal<usize>,
    choose: impl Fn(Choice) + 'static,
) -> impl IntoElement {
    let current = move || {
        item.with(|choice| {
            ui.board.with(|b| match &choice.action {
                Action::Join(pin) => ui.host.get() == choice.target && b.identity == **pin,
                Action::Workspace(shared::Operation::Session) => {
                    choice.target == b.identity.session
                }
                _ => false,
            })
        })
    };
    let active = move || selected.get() == i.get();
    let anchor = element_ref();
    effect(move || {
        if active() {
            let mut options = nsh_core::RevealOptions::default();
            options.vertical = nsh_core::ScrollAlignment::Nearest;
            options.animated = false;
            anchor.reveal(options);
        }
    });
    view()
        .child(dynamic(move || {
            let n = i.get();
            let host = item.with(|choice| match &choice.action {
                Action::Join(_)
                    if n == 0
                        || choices.with(|rows| {
                            rows.get(n - 1).is_some_and(|r| r.target != choice.target)
                        }) =>
                {
                    Some(choice.target.clone())
                }
                Action::Workspace(shared::Operation::Session) if n == 0 => Some(ui.host.get()),
                _ => None,
            });
            host.map_or_else(
                || view().absolute().into_element(),
                |h| heading(h).into_element(),
            )
        }))
        .child(
            view()
                .element_ref(&anchor)
                .h(px(30.))
                .flex_row()
                .items_center()
                .rounded(px(6.))
                .gap(px(9.))
                .px(px(9.))
                .bg(move || ink(if active() { ACCENT } else { RAISED }))
                .hover(|s| s.bg(move || ink(if active() { ACCENT } else { HOVER })))
                .cursor_pointer()
                .on_press(move || choose(item.get_untracked()))
                .child(view().w(px(14.)).child(dynamic(move || {
                    let glyph = match item.get().action {
                        Action::Create => "Plus",
                        Action::Host if item.get().target == "Local" => "Computer",
                        Action::Host => "Host",
                        _ if current() => "Check",
                        _ => return view().absolute().into_element(),
                    };
                    icon(glyph, if active() { BASE } else { TEXT }, 14.).into_element()
                })))
                .child(
                    text(move || item.get().name)
                        .text_size(px(13.))
                        .text_color(move || ink(if active() { BASE } else { TEXT }))
                        .number_of_lines(1)
                        .flex_1(),
                )
                .child(
                    text(move || {
                        let n = i.get() + 1;
                        if n > 9 {
                            return String::new();
                        }
                        Keystroke::parse_with(&commands::number_key(n), apple_keys())
                            .map(|k| k.label(os(), apple_keys()))
                            .unwrap_or_default()
                    })
                    .text_size(px(12.))
                    .text_color(move || ink(if active() { BASE } else { MUTED })),
                ),
        )
}

pub(super) fn all_hosts(ui: Ui) {
    let query = ui.draft.get_untracked();
    ui.open(Panel::Sessions);
    ui.draft.set(query);
}

pub(super) fn footer(ui: Ui, panel: Panel) -> impl IntoElement {
    let add = move || {
        let query = ui.draft.get_untracked();
        ui.open(Panel::Ask(WorkspaceDialog::NewSession));
        ui.draft.set(query.trim().into())
    };
    let mut footer = view().border_t_1().border_color(paint(LINE)).pt(px(4.));
    if untracked(|| ui.connected()) {
        let mut hint = String::new();
        if let Some(binding) = commands::bindings()
            .iter()
            .find(|b| b.action == commands::Action::Open(Panel::Ask(WorkspaceDialog::NewSession)))
        {
            let claimed = untracked(|| Overrides::claimed(ui));
            hint = untracked(|| binding.label(ui, &claimed));
            for key in binding.keys(&ui.overrides.get_untracked()) {
                if Keystroke::parse_with(key, apple_keys()).is_ok_and(|k| !claimed.contains(&k)) {
                    shortcut(key, add)
                }
            }
        }
        footer = footer.child(link("Plus", "New session", hint, add));
    }
    if panel == Panel::Switch {
        footer = footer.child(link("Host", "All hosts", String::new(), move || {
            all_hosts(ui)
        }));
    }
    footer.child(link("AddHost", "Add SSH host", String::new(), move || {
        ui.open(Panel::AddHost)
    }))
}

fn link(
    glyph: &'static str,
    name: &'static str,
    hint: String,
    action: impl Fn() + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .h(px(30.))
        .gap(px(9.))
        .px(px(9.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(paint(HOVER)))
        .on_press(action)
        .child(icon(glyph, MUTED, 14.))
        .child(
            text(name)
                .flex_1()
                .text_size(px(13.))
                .text_color(paint(TEXT)),
        )
        .child(text(hint).text_color(paint(MUTED)).text_size(px(12.)))
}

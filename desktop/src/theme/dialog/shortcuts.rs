use super::*;
use crate::commands::{Overrides, bindings};
use nsh_core::keymap::{Keystroke, shifted};

fn recorded(event: &nsh_core::KeyEvent) -> Option<String> {
    if event.repeat {
        return None;
    }
    // NSH matches the physical key. A shifted symbol or an Option-modified
    // letter reported by the current input source can be a different glyph.
    let code: &str = &event.code;
    let key = match code {
        "Backquote" => "`",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Comma" => ",",
        "Equal" => "=",
        "Minus" => "-",
        "Period" => ".",
        "Quote" => "'",
        "Semicolon" => ";",
        "Slash" => "/",
        _ => code
            .strip_prefix("Key")
            .or_else(|| code.strip_prefix("Digit"))
            .unwrap_or(&event.key),
    }
    .to_ascii_lowercase();
    let base;
    let key = match key.as_str() {
        "control" | "alt" | "shift" | "meta" | "escape" | "unidentified" => return None,
        " " => "space",
        s if event.modifiers.shift && s.len() == 1 && code.is_empty() => {
            let c = char::from(s.as_bytes()[0]);
            base = ('!'..='~')
                .find(|&b| shifted(b) == c && b != c)
                .unwrap_or(c)
                .to_string();
            &base
        }
        other => other.strip_prefix("arrow").unwrap_or(other),
    };
    let mut stroke = Keystroke::parse_with(key, apple_keys()).ok()?;
    stroke.modifiers = event.modifiers;
    Some(stroke.to_string())
}

pub(super) fn editor(ui: Ui, name: &'static str) -> View {
    let message = signal(String::new());
    let draft = signal(String::new());
    let apply = move |shortcut: Option<&str>| match Overrides::update(ui, name, shortcut) {
        Ok(()) => ui.recording.set(None),
        Err(error) => message.set(error),
    };
    let save = move || {
        let value = draft.get_untracked();
        if !value.trim().is_empty() {
            apply(Some(&value));
        }
    };
    let recorder = element_ref();
    set_timeout(std::time::Duration::from_millis(16), move || {
        recorder.focus()
    });
    view()
        .gap(px(14.))
        .child(
            text(name)
                .text_size(px(15.))
                .text_color(paint(TEXT))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            view()
                .h(px(64.))
                .rounded(px(9.))
                .border_1()
                .border_color(paint(ACCENT))
                .bg(paint(BASE))
                .label("Shortcut recorder")
                .element_ref(&recorder)
                .focusable(true)
                .capture_keys(KeyCapture::All)
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_press(move || recorder.focus())
                .on_key_down(move |event: &nsh_core::KeyEvent| {
                    if let Some(key) = recorded(event) {
                        draft.set(key);
                        message.set(String::new());
                    }
                })
                .child(
                    text(move || {
                        Keystroke::parse_with(&draft.get(), apple_keys())
                            .ok()
                            .map(|k| k.label(os(), apple_keys()))
                            .unwrap_or_else(|| "Press a shortcut".into())
                    })
                    .text_color(paint(TEXT))
                    .text_size(px(17.)),
                ),
        )
        .child(hint("Or type a combination like Ctrl+Shift+L."))
        .child(crate::dialogs::field("Key combination", draft, false, save))
        .child(when(
            move || !message.get().is_empty(),
            move || {
                text(move || message.get())
                    .text_color(paint(DANGER))
                    .text_size(px(12.))
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(view().flex_1())
                .child(button("Cancel", false, move || ui.recording.set(None)))
                .child(
                    button("Save shortcut", true, save)
                        .disabled(move || draft.get().trim().is_empty()),
                ),
        )
        .child(
            view()
                .flex_row()
                .gap(px(7.))
                .child(button("Remove shortcut", false, move || apply(Some(""))))
                .child(when(
                    move || ui.overrides.with(|s| s.custom(name)),
                    move || button("Reset to default", false, move || apply(None)),
                )),
        )
}

fn list(ui: Ui, query: Signal<String>) -> View {
    let claimed = computed(move || Overrides::claimed(ui));
    let mut view = section("Workspace")
        .child(hint(
            "Shortcuts apply on this device. Host shortcuts take priority while connected.",
        ))
        .child(crate::dialogs::field(
            "Filter shortcuts",
            query,
            false,
            || {},
        ));
    for binding in bindings() {
        let name = binding.name;
        view = view.child(when(
            move || {
                name.to_lowercase()
                    .contains(&query.get().trim().to_lowercase())
            },
            move || {
                row(name)
                    .label(format!("Edit {name} shortcut"))
                    .px(px(7.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(paint(HOVER)))
                    .on_press(move || ui.recording.set(Some(name)))
                    .child(when(
                        move || claimed.with(|keys| binding.claimed(ui, keys)),
                        || {
                            text("Host override")
                                .text_color(paint(WARNING))
                                .text_size(px(11.))
                        },
                    ))
                    .child(
                        text(move || {
                            let label = claimed.with(|keys| binding.label(ui, keys));
                            if label.is_empty() {
                                "—".to_owned()
                            } else {
                                label
                            }
                        })
                        .text_color(paint(MUTED))
                        .text_size(px(12.)),
                    )
                    .child(icon("Edit", MUTED, 13.))
            },
        ));
    }
    view.child(row("Select tab").child(hint(if apple_keys() {
        "⌘1 – ⌘9"
    } else {
        "Ctrl+Shift+1 – 9"
    })))
}

pub(super) fn page(ui: Ui) -> View {
    let query = signal(String::new());
    view().child(dynamic(move || {
        if let Some(binding) = ui
            .recording
            .get()
            .and_then(|name| bindings().iter().find(|b| b.name == name))
        {
            editor(ui, binding.name)
        } else {
            list(ui, query)
        }
    }))
}

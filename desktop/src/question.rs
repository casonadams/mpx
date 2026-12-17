//! A Rex Lua question can originate on a different device. Always show
//! the server and action, and keep the text separate from terminal input.
use crate::{
    controls::*,
    dialogs::field,
    state::{Panel, Ui},
};
use mpx::rex::{prompt::Kind, workspace::Answers};
use nsh_core::prelude::*;

pub fn dialog(ui: Ui) -> impl IntoElement {
    let Some((action, spec)) = ui
        .question
        .with(|q| q.as_ref().map(|q| (q.action.clone(), q.prompt.clone())))
    else {
        return view().into_element();
    };
    let draft = signal(spec.value.clone());
    let answers = signal(Answers::new(spec.clone()));
    let list = element_ref();
    let multiple = spec.multiple;
    let pick = spec.kind == Kind::Pick;
    let hint = if spec.placeholder.is_empty() {
        if pick { "Filter choices" } else { "Enter text" }.to_owned()
    } else {
        spec.placeholder.clone()
    };
    let submit = if spec.confirm.is_empty() {
        "Submit".to_owned()
    } else {
        spec.confirm.clone()
    };
    let answer = move || {
        if ui.panel.get_untracked() != Panel::Question
            || !ui.question.with(|q| {
                q.as_ref().is_some_and(|q| {
                    answers.with_untracked(|a| std::sync::Arc::ptr_eq(&a.prompt, &q.prompt))
                })
            })
        {
            return;
        }
        let Some(result) = answers.with_untracked(Answers::selection) else {
            return;
        };
        if let Some(question) = ui.question.replace(None)
            && let Err(e) = question.respond(result)
        {
            ui.error.set(e.to_string());
        }
        ui.dismiss();
    };
    effect(move || {
        let text = draft.get();
        answers.update(|a| a.edit(text));
        if pick {
            list.scroll_to_offset(px(0.), false);
        }
    });
    let keys = KeyOptions {
        when: nsh_core::keymap::When::Always,
        repeat: true,
        ..Default::default()
    };
    on_key_with("ctrl+u", keys, move |_| draft.set(String::new()));
    if pick {
        // The terminal can still own Enter until it receives the blur event.
        // Let a quick Down, Enter answer this picker even in that first frame.
        on_key_with(
            "enter",
            KeyOptions {
                repeat: false,
                over_focused: nsh_core::keymap::OverFocused::Always,
                ..keys
            },
            move |_| answer(),
        );
        for (key, step) in [("up", -1), ("down", 1)] {
            on_key_with(key, keys, move |_| {
                answers.update(|a| a.step(step));
                let offset = answers.with_untracked(|a| a.cursor.saturating_sub(3));
                list.scroll_to_offset(px(offset as f32 * 36.), false);
            });
        }
        if multiple {
            on_key_with("tab", keys, move |_| answers.update(Answers::toggle));
        }
    }
    let who = format!("{}  ·  {}", ui.host.get_untracked(), action);
    let height = px(36. * answers.with_untracked(Answers::len).clamp(1, 7) as f32);
    view()
        .p(px(20.))
        .gap(px(12.))
        .child(
            view()
                .gap(px(5.))
                .child(
                    text(who)
                        .text_color(paint(ACCENT))
                        .text_size(px(12.))
                        .number_of_lines(1),
                )
                .child(
                    text(spec.title.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(paint(TEXT))
                        .text_size(px(18.))
                        .number_of_lines(2),
                ),
        )
        .child(field(hint, draft, true, answer))
        .child(when(
            move || pick,
            move || {
                virtual_list(
                    move || answers.with(Answers::len),
                    move |pos| {
                        let active = move || answers.with(|a| a.cursor == pos.index());
                        view()
                            .h(px(36.))
                            .justify_center()
                            .px(px(9.))
                            .rounded(px(6.))
                            .bg(move || ink(if active() { ACTIVE } else { RAISED }))
                            .hover(|style| style.bg(paint(HOVER)))
                            .cursor_pointer()
                            .on_press(move || {
                                let index = pos.index();
                                if answers.with_untracked(|a| index >= a.len()) {
                                    return;
                                }
                                answers.update(|a| {
                                    a.cursor = index;
                                    if multiple {
                                        a.toggle()
                                    }
                                });
                                if !multiple {
                                    answer()
                                }
                            })
                            .child(
                                text(move || {
                                    answers.with(|a| a.row(pos.index()).unwrap_or_default())
                                })
                                .text_size(px(14.))
                                .text_color(paint(TEXT))
                                .number_of_lines(1),
                            )
                    },
                )
                .element_ref(&list)
                .h(height)
                .empty(
                    text("No matches")
                        .text_color(paint(MUTED))
                        .text_size(px(13.)),
                )
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(when(
                    move || multiple,
                    move || {
                        text("Tab to toggle")
                            .text_size(px(12.))
                            .text_color(paint(MUTED))
                    },
                ))
                .child(view().flex_1())
                .child(button("Cancel", false, move || ui.dismiss()))
                .child(button(submit, true, answer)),
        )
        .into_element()
}

use nsh_base::{button, theme};
use nsh_core::prelude::*;

use crate::{MONO, card, heading};

#[derive(Clone, Copy, PartialEq)]
enum Example {
    Panes,
    Tasks,
}

impl Example {
    fn label(self) -> &'static str {
        match self {
            Self::Panes => "Panes",
            Self::Tasks => "Background tasks",
        }
    }

    fn commands(self) -> &'static str {
        match self {
            Self::Panes => {
                "$ mpx\n\nCtrl-b %  Split side by side\nCtrl-b z  Zoom the active pane\nCtrl-b d  Detach from the session"
            }
            Self::Tasks => {
                "$ mpx run --name tests -- cargo test\n$ mpx logs -f tests\n$ mpx wait tests"
            }
        }
    }
}

pub(super) fn demo() -> impl IntoElement {
    let selected = signal(Example::Panes);
    card()
        .flex_1()
        .min_w(px(260.0))
        .gap_3()
        .child(heading("Quick start", 2))
        .child(
            view().flex_row().flex_wrap().gap_2().children(
                [Example::Panes, Example::Tasks]
                    .into_iter()
                    .map(move |example| {
                        let active = move || selected.get() == example;
                        button()
                            .on_press(move || selected.set(example))
                            .selected(active)
                            .border_1()
                            .border_color(move || theme().border)
                            .rounded_md()
                            .px_3()
                            .py_2()
                            .bg(move || {
                                if active() {
                                    theme().primary
                                } else {
                                    theme().muted
                                }
                            })
                            .focus_visible(|s| {
                                s.outline(px(2.0)).outline_color(move || theme().ring)
                            })
                            .child(text(example.label()).text_sm().text_color(move || {
                                if active() {
                                    theme().primary_foreground
                                } else {
                                    theme().foreground
                                }
                            }))
                    }),
            ),
        )
        .child(
            view()
                .bg(rgb(0x0b1711))
                .rounded_md()
                .p_4()
                .min_h(px(152.0))
                .child(
                    text(move || selected.get().commands())
                        .font_family(MONO)
                        .text_sm()
                        .text_color(rgb(0xb5ebc7)),
                ),
        )
}

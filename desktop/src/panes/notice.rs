//! A bell must not take a row from the running terminal. Keep transient
//! notices independent of the shared grid, input focus and scroll position.
use super::*;

impl Ui {
    pub(crate) fn dismiss_notice(self) {
        self.dismissed_notice.set(
            self.board
                .with_untracked(|b| b.notice.as_ref().map(|n| n.until)),
        );
    }
}

pub(super) fn overlay(ui: Ui) -> impl IntoElement {
    use crate::theme::NoticePosition::*;
    let message = computed(move || {
        if ui.panel.get() != Panel::None
            || !ui.connected()
            || !ui.settings.with(|s| s.notifications.reports)
        {
            return None;
        }
        ui.board.with(|b| {
            let n = b.notice.as_ref()?;
            if ui.marked(&b.active, true)
                || ui.dismissed_notice.get() == Some(n.until)
                || !b.panes.iter().any(|p| p.item.id == n.block)
            {
                return None;
            }
            Some(n.clone())
        })
    });
    dynamic(move || {
        let Some(notice) = message.get() else {
            return view().absolute().into_element();
        };
        let position = ui.settings.with(|s| s.notifications.position);
        let width = move || (ui.surface_size.get().0 - 20.).clamp(0., 350.);
        let row = view()
            .absolute()
            .z_index(1027)
            .flex_row()
            .items_center()
            .w(move || px(width()))
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(5.))
            .py(px(6.))
            .rounded(px(11.))
            .bg(paint(RAISED))
            .border_1()
            .border_color(paint(LINE))
            .shadow_lg();
        let row = match position {
            TopLeft | BottomLeft => row.left(px(10.)),
            TopRight | BottomRight => row.right(px(10.)),
            TopCenter | BottomCenter => {
                row.left(move || px((ui.surface_size.get().0 - width()) / 2.))
            }
        };
        let row = match position {
            TopLeft | TopCenter | TopRight => row.top(px(10.)),
            _ => row.bottom(px(10.)),
        };
        row.child(icon("Activity", ACCENT, 16.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .cursor_pointer()
                    .label("Show reporting pane")
                    .on_press(move || {
                        if message.with_untracked(|n| {
                            n.as_ref()
                                .is_some_and(|n| n.until == notice.until && n.block == notice.block)
                        }) {
                            ui.dismiss_notice();
                            ui.submit(Edit::FocusPane(&notice.block));
                        }
                    })
                    .child(
                        text(notice.text)
                            .text_color(paint(TEXT))
                            .text_size(px(13.))
                            .number_of_lines(2),
                    ),
            )
            .child(action("Close", "Dismiss notification", move || {
                ui.dismiss_notice()
            }))
            .into_element()
    })
}

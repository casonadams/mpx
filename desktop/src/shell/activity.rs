//! Activity uses status snapshots and the session event stream without mounting background terminals.
use super::*;
use mpx::rex::workspace::{Edit, Progress, Report};

fn tone(state: Option<Progress>) -> Tone {
    use Progress::*;
    match state {
        Some(Error) => DANGER,
        Some(Blocked | Paused) => WARNING,
        Some(Working) => ACCENT,
        Some(Done) => |p| p.ansi[2],
        Some(Idle) | None => MUTED,
    }
}

pub(super) fn badge(ui: Ui, tab: ReadSignal<(usize, Item)>) -> impl IntoElement {
    let report = computed(move || {
        let settings = ui.settings.with(|s| s.notifications);
        if !settings.tab_activity || !ui.connected() {
            return None;
        }
        if tab.with(|(_, item)| ui.marked(&item.id, true)) {
            return None;
        }
        tab.with(|(_, item)| {
            ui.board.with(|b| {
                b.locations
                    .iter()
                    .filter(|p| p.window == item.id)
                    .filter_map(|p| b.reports.get(&p.item.id))
                    .filter(|r| r.state != Progress::Idle && settings.enabled(r.state))
                    .min_by_key(|r| r.state)
                    .cloned()
            })
        })
    });
    dynamic(move || {
        let Some(report) = report.get() else {
            return view().absolute();
        };
        let color = tone(Some(report.state));
        view()
            .w(px(7.))
            .h(px(7.))
            .rounded(px(4.))
            .bg(paint(color))
            .label(format!("Tab activity · {}", report.text))
            .tooltip(text(report.text))
    })
}

#[derive(Clone, PartialEq)]
struct Entry {
    session: String,
    block: Item,
    tab: String,
    report: Option<Report>,
    heading: Option<String>,
}

fn entries(ui: Ui, filter: &str) -> Vec<Entry> {
    let settings = ui.settings.with(|s| s.notifications);
    if !ui.connected() {
        return Vec::new();
    }
    ui.board.with(|b| {
        let Some(session) = b.selected() else {
            return Vec::new();
        };
        let tabs = b
            .windows
            .iter()
            .map(|t| (&t.id, &t.label))
            .collect::<std::collections::HashMap<_, _>>();
        let mut rows = Vec::new();
        for loc in &b.locations {
            let report = b.reports.get(&loc.item.id);
            if !report.map_or(settings.include_idle, |r| settings.enabled(r.state)) {
                continue;
            }
            let Some(&tab) = tabs.get(&loc.window) else {
                continue;
            };
            if !filter.is_empty()
                && ![
                    loc.item.label.as_str(),
                    tab.as_str(),
                    report.map_or("", |r| r.text.as_str()),
                ]
                .iter()
                .any(|value| value.to_lowercase().contains(filter))
            {
                continue;
            }
            rows.push(Entry {
                session: session.id.clone(),
                block: loc.item.clone(),
                tab: tab.clone(),
                report: report.cloned(),
                heading: None,
            });
        }
        if settings.priority {
            rows.sort_by_key(|e| (e.report.is_none(), e.report.as_ref().map(|r| r.state)));
        }
        let mut last = None;
        for row in &mut rows {
            let title = if settings.priority {
                row.report
                    .as_ref()
                    .map_or_else(|| "No report".into(), |r| format!("{:?}", r.state))
            } else {
                session.label.clone()
            };
            if last.as_ref() != Some(&title) {
                last = Some(title.clone());
                row.heading = Some(title);
            }
        }
        rows
    })
}

fn focus(ui: Ui, entry: &Entry) {
    if ui.session() == entry.session
        && ui
            .board
            .with_untracked(|b| b.locations.iter().any(|p| p.item.id == entry.block.id))
    {
        ui.submit(Edit::FocusPane(&entry.block.id));
        ui.dismiss();
    }
}

fn card(ui: Ui, row: ReadSignal<Entry>, selection: Signal<Option<String>>) -> impl IntoElement {
    let active =
        computed(move || row.with(|r| selection.with(|id| id.as_ref() == Some(&r.block.id))));
    let target = element_ref();
    effect(move || {
        if active.get() {
            let mut options = nsh_core::RevealOptions::default();
            options.vertical = nsh_core::ScrollAlignment::Nearest;
            options.animated = false;
            target.reveal(options);
        }
    });
    view()
        .gap(px(5.))
        .child(when(
            move || row.with(|e| e.heading.is_some()),
            move || {
                text(move || row.get().heading.unwrap_or_default())
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(paint(MUTED))
                    .mt(px(8.))
                    .ml(px(6.))
            },
        ))
        .child(
            view()
                .element_ref(&target)
                .flex_row()
                .p(px(9.))
                .gap(px(8.))
                .rounded(px(10.))
                .bg(move || {
                    if active.get() {
                        ink(ACTIVE)
                    } else {
                        ink(SIDEBAR).alpha(0.)
                    }
                })
                .on_press(move || focus(ui, &row.get_untracked()))
                .cursor_pointer()
                .hover(|s| s.bg(paint(HOVER)))
                .child(dynamic(move || {
                    icon(
                        "Terminal",
                        tone(row.with(|r| r.report.as_ref().map(|v| v.state))),
                        16.,
                    )
                }))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(3.))
                        .child(
                            text(move || row.get().block.label)
                                .number_of_lines(1)
                                .text_size(px(13.))
                                .text_color(paint(TEXT))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            text(move || row.get().tab)
                                .number_of_lines(1)
                                .text_size(px(12.))
                                .text_color(paint(MUTED)),
                        )
                        .child(when(
                            move || row.with(|r| r.report.is_some()),
                            move || {
                                view()
                                    .rounded(px(5.))
                                    .px(px(6.))
                                    .py(px(3.))
                                    .bg(paint(HOVER))
                                    .child(
                                        text(move || {
                                            row.get().report.map(|r| r.text).unwrap_or_default()
                                        })
                                        .text_size(px(11.))
                                        .text_color(paint(TEXT))
                                        .number_of_lines(2),
                                    )
                            },
                        )),
                ),
        )
}

pub(crate) fn list(ui: Ui) -> impl IntoElement {
    let query = signal(String::new());
    let rows = computed(move || query.with(|text| entries(ui, &text.trim().to_lowercase())));
    let selection = activity_keys(ui, query, rows);
    view()
        .label("Activity popover")
        .min_h(px(0.))
        .p(px(8.))
        .gap(px(5.))
        .child(
            view()
                .flex_row()
                .items_center()
                .pl(px(5.))
                .child(
                    text("Activity")
                        .text_color(paint(TEXT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(14.))
                        .flex_1(),
                )
                .child(
                    view()
                        .px(px(7.))
                        .py(px(4.))
                        .cursor_pointer()
                        .rounded(px(6.))
                        .bg(paint(RAISED))
                        .on_press(move || {
                            crate::theme::change(ui, |s| {
                                s.notifications.priority = !s.notifications.priority
                            })
                        })
                        .child(
                            text(move || {
                                if ui.settings.with(|s| s.notifications.priority) {
                                    "By priority"
                                } else {
                                    "By session"
                                }
                            })
                            .text_color(paint(MUTED))
                            .text_size(px(11.)),
                        ),
                )
                .child(action("Close", "Close activity", move || {
                    ui.toggle_activity()
                })),
        )
        .child(
            text(move || {
                ui.board.with(|b| {
                    b.selected()
                        .map(|s| format!("{} · {}", ui.host.get(), s.label))
                        .unwrap_or_default()
                })
            })
            .text_color(paint(MUTED))
            .text_size(px(11.))
            .ml(px(5.))
            .number_of_lines(1),
        )
        .child(when(
            move || rows.with(Vec::is_empty),
            move || {
                text(move || {
                    if !query.with(String::is_empty) {
                        "No matching activity"
                    } else if ui.connected() {
                        "No activity reported"
                    } else {
                        "Disconnected"
                    }
                })
                .text_size(px(13.))
                .text_color(paint(MUTED))
                .p(px(10.))
            },
        ))
        .child(
            scroll()
                .max_h(px(280.))
                .min_h(px(0.))
                .child(view().gap(px(3.)).child(each(
                    move || rows.get(),
                    |e: &Entry| (e.session.clone(), e.block.id.clone()),
                    move |row, _| card(ui, row, selection),
                ))),
        )
        .child(crate::dialogs::field(
            "Filter activity",
            query,
            true,
            move || {
                rows.with_untracked(|rows| {
                    if let Some(entry) = rows.iter().find(|row| {
                        selection.with_untracked(|id| id.as_ref() == Some(&row.block.id))
                    }) {
                        focus(ui, entry);
                    }
                });
            },
        ))
}

fn activity_keys(ui: Ui, query: Signal<String>, rows: Memo<Vec<Entry>>) -> Signal<Option<String>> {
    use nsh_core::keymap::{OverFocused, When};
    let selection = signal(None);
    effect(move || {
        query.get();
        selection.set(rows.with_untracked(|rows| rows.first().map(|e| e.block.id.clone())));
    });
    let options = KeyOptions {
        when: When::Always,
        over_focused: OverFocused::Always,
        repeat: true,
        ..Default::default()
    };
    for (key, delta) in list_keys(ui.settings.with_untracked(|s| s.interface.vim_lists)) {
        on_key_with(key, options, move |_| {
            rows.with_untracked(|rows| {
                let current = rows
                    .iter()
                    .position(|e| selection.with_untracked(|id| id.as_ref() == Some(&e.block.id)));
                let index = current
                    .map_or(0, |index| index.saturating_add_signed(delta))
                    .min(rows.len().saturating_sub(1));
                selection.set(rows.get(index).map(|entry| entry.block.id.clone()));
            });
        });
    }
    let claimed = untracked(|| crate::commands::Overrides::claimed(ui));
    if let Some(binding) = crate::commands::bindings()
        .iter()
        .find(|b| b.action == crate::commands::Action::Activity)
        && !binding.claimed(ui, &claimed)
    {
        ui.overrides.with_untracked(|overrides| {
            for key in binding.keys(overrides) {
                on_key_with(
                    key,
                    KeyOptions {
                        repeat: false,
                        ..options
                    },
                    move |_| ui.dismiss(),
                );
            }
        });
    }
    selection
}

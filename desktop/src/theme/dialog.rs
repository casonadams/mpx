use super::{Cursor, Highlight, Layout, Settings, Theme, Visibility, change};
use crate::{
    controls::*,
    state::{Panel, Ui},
};
use nsh_core::prelude::*;

mod agents;
mod catalog;
pub(crate) use catalog::matches;
mod controls;
pub(crate) use controls::switch;
use controls::*;
mod themes;
pub(super) use themes::install;
use themes::{scheme, themes};
fn borders(ui: Ui) -> View {
    use Highlight::*;
    let mut colors = row("Border color");
    for (color, name) in [
        (Accent, "Accent"),
        (Red, "Red"),
        (Yellow, "Yellow"),
        (Green, "Green"),
        (Cyan, "Cyan"),
        (Blue, "Blue"),
        (Magenta, "Magenta"),
        (Text, "Text"),
    ] {
        colors = colors.child(
            view()
                .w(px(22.))
                .h(px(22.))
                .rounded(px(11.))
                .p(px(2.))
                .border_1()
                .border_color(move || {
                    ink(if ui.settings.with(|s| s.interface.border == color) {
                        TEXT
                    } else {
                        RAISED
                    })
                })
                .cursor_pointer()
                .label(name)
                .tooltip(text(name))
                .on_press(move || change(ui, |s| s.interface.border = color))
                .child(
                    view()
                        .flex_1()
                        .rounded(px(10.))
                        .bg(move || rgb(color.color(&super::current()))),
                ),
        );
    }
    colors
}

fn materials(ui: Ui) -> View {
    section("Window")
        .child(segment(
            ui,
            "Interface style",
            [(false, "Classic"), (true, "Glass")],
            |s| &mut s.interface.glass,
        ))
        .child(when(
            move || ui.settings.with(|s| s.interface.glass),
            move || {
                step(ui, "Window transparency", "%", (0, 70, 5), |s| {
                    &mut s.interface.transparency
                })
            },
        ))
}

fn animation(ui: Ui) -> View {
    use crate::theme::Motion::*;
    section("Animation")
        .child(segment(
            ui,
            "Animation style",
            [(Snappy, "Snappy"), (Natural, "Natural"), (Off, "Off")],
            |s| &mut s.interface.motion,
        ))
        .child(when(reduce_motion, || {
            hint("Reduce Motion is on. Animations are paused.")
        }))
}

fn toolbar(ui: Ui) -> View {
    use Visibility::*;
    let visibility = [(Always, "Always"), (Hover, "Hover"), (Hidden, "Hidden")];
    section("Toolbar")
        .child(choices(
            "Tab position",
            [
                (Layout::Top, "Top"),
                (Layout::Left, "Left"),
                (Layout::Right, "Right"),
            ],
            move || ui.side(),
            move |layout| {
                ui.sidebar.set(true);
                change(ui, |s| s.interface.layout = layout);
            },
        ))
        .child(segment(ui, "Toolbar", visibility, |s| {
            &mut s.interface.toolbar
        }))
        .child(toggle(ui, "Number tabs", |s| {
            &mut s.interface.numbered_tabs
        }))
        .child(toggle(ui, "Show terminal dimensions", |s| {
            &mut s.interface.show_dimensions
        }))
        .child(toggle(ui, "Show working directories", |s| {
            &mut s.interface.show_directory
        }))
        .child(step(ui, "Sidebar text size", " pt", (10, 20, 1), |s| {
            &mut s.interface.sidebar_size
        }))
        .child(when(
            move || {
                ui.settings.with(|s| {
                    s.interface.sidebar_width != super::Interface::default().sidebar_width
                })
            },
            move || {
                row("Sidebar width").child(button("Reset sidebar width", false, move || {
                    change(ui, |s| {
                        s.interface.sidebar_width = super::Interface::default().sidebar_width
                    });
                }))
            },
        ))
}

fn panes(ui: Ui) -> View {
    use Visibility::*;
    let visibility = [(Always, "Always"), (Hover, "Hover"), (Hidden, "Hidden")];
    section("Panes")
        .child(segment(
            ui,
            "Density",
            [(false, "Comfortable"), (true, "Compact")],
            |s| &mut s.interface.compact,
        ))
        .child(segment(ui, "Pane headers", visibility, |s| {
            &mut s.interface.headers
        }))
        .child(step(ui, "Horizontal padding", " px", (0, 32, 1), |s| {
            &mut s.interface.padding_x
        }))
        .child(step(ui, "Vertical padding", " px", (0, 24, 1), |s| {
            &mut s.interface.padding_y
        }))
}

fn splits_focus(ui: Ui) -> View {
    section("Splits & focus")
        .child(toggle(ui, "Balance panes on split and close", |s| {
            &mut s.auto_balance
        }))
        .child(toggle(ui, "Focus follows mouse", |s| {
            &mut s.focus_follows_mouse
        }))
}

fn active_panes(ui: Ui) -> View {
    section("Active panes")
        .child(toggle(ui, "Highlight active pane", |s| {
            &mut s.interface.highlight
        }))
        .child(toggle(ui, "Animate active pane highlight", |s| {
            &mut s.interface.fade_border
        }))
        .child(borders(ui))
        .child(step(ui, "Border opacity", "%", (0, 100, 5), |s| {
            &mut s.interface.border_opacity
        }))
}

fn inactive_panes(ui: Ui) -> View {
    section("Inactive panes")
        .child(toggle(ui, "Dim inactive panes", |s| &mut s.dim_inactive))
        .child(step(ui, "Content opacity", "%", (10, 100, 5), |s| {
            &mut s.interface.inactive_opacity
        }))
        .child(step(ui, "Surface opacity", "%", (10, 100, 5), |s| {
            &mut s.interface.surface_opacity
        }))
}

fn padding(ui: Ui) -> View {
    section("Padding")
        .child(segment(
            ui,
            "Fill with program colors",
            [
                (super::Fill::Off, "Off"),
                (super::Fill::Auto, "Automatic"),
                (super::Fill::Always, "Always"),
            ],
            |s| &mut s.interface.fill,
        ))
        .child(toggle(ui, "Include pane header", |s| {
            &mut s.interface.include_header
        }))
}

fn keyboard_and_trackpad(ui: Ui) -> View {
    section("Keyboard and Trackpad")
        .child(toggle(ui, "Vim motions in list search fields", |s| {
            &mut s.interface.vim_lists
        }))
        .child(toggle(ui, "Use trackpad gestures", |s| {
            &mut s.interface.gestures
        }))
        .child(hint("Spread to zoom a pane or pinch to restore it."))
        .child(when(
            move || ui.settings.with(|s| s.interface.gestures),
            move || {
                use super::SidebarGesture::*;
                segment(
                    ui,
                    "Show or hide sidebar",
                    [
                        (Off, "Off"),
                        (Swipe, "Swipe"),
                        (
                            OptionSwipe,
                            if apple_keys() {
                                "⌥ Swipe"
                            } else {
                                "Alt Swipe"
                            },
                        ),
                    ],
                    |s| &mut s.interface.sidebar_gesture,
                )
            },
        ))
}

fn floating_panes(ui: Ui) -> View {
    use super::Corner::*;
    section("Floating panes").child(segment(
        ui,
        "Minimized panes",
        [
            (TopLeft, "↖"),
            (TopRight, "↗"),
            (BottomLeft, "↙"),
            (BottomRight, "↘"),
        ],
        |s| &mut s.interface.minimized,
    ))
}

fn closing(ui: Ui) -> View {
    use mpx::rex::workspace::UndoTime::*;
    section("Closing tabs")
        .child(segment(ui, "Closing last tab", [(false, "Keep session"), (true, "Close session")], |s| &mut s.interface.close_session))
        .child(hint("Applies when you close the last tab or its last pane in this app."))
        .child(segment(ui, "Undo Close", [(Off, "Off"), (Fifteen, "15 s"), (Thirty, "30 s"), (Minute, "1 min")], |s| &mut s.interface.undo_time))
        .child(hint("Closed programs keep running during the undo period. Shorter limits require an updated mpx server."))
}

fn tab_style(ui: Ui) -> View {
    use super::{IconColor, ShellIcon};
    section("Tabs and icons")
        .child(step(ui, "Sidebar tab icons", "", (0, 3, 1), |s| {
            &mut s.interface.sidebar_icons
        }))
        .child(step(ui, "Top tab icons", "", (0, 5, 1), |s| {
            &mut s.interface.strip_icons
        }))
        .child(hint(
            "Numbered tabs show the shortcut number in place of icons.",
        ))
        .child(toggle(ui, "Fill tab bar equally", |s| {
            &mut s.interface.fill_tabs
        }))
        .child(segment(
            ui,
            "Use icon colors",
            [
                (IconColor::Always, "Always"),
                (IconColor::ActivePanes, "Active pane"),
                (IconColor::ActiveTabs, "Active tab"),
                (IconColor::Never, "Never"),
            ],
            |s| &mut s.interface.icon_color,
        ))
        .child(segment(
            ui,
            "Shell icon",
            [
                (ShellIcon::Default, "Default"),
                (ShellIcon::Theme, "Theme"),
                (ShellIcon::Accent, "Accent"),
            ],
            |s| &mut s.interface.shell_icon,
        ))
}

fn quick(ui: Ui) -> View {
    use crate::tray::QUICK;
    use nsh_core::element::desktop::MenuItem;
    let Some(app) = ui.app else {
        return view().absolute();
    };
    let hosts = move || {
        let mut names = vec!["Local".to_owned()];
        ui.profiles
            .with_untracked(|p| names.extend(p.hosts.iter().map(|p| p.label.clone())));
        let menu = names.into_iter().map(|host| {
            MenuItem::new(&host)
                .checked(app.quick_host() == host)
                .on_select(move || app.choose_quick_host(host.clone()))
        });
        popup(menu.collect(), None);
    };
    let hint_text =
        "Show a separate terminal above other apps. Close and reopen that window to switch hosts.";
    section(QUICK)
        .child(hint(hint_text))
        .child(row("Host").child(dynamic(move || {
            button(app.quick_host(), false, hosts).label("Quick Terminal host")
        })))
        .child(switch(
            "Hide when focus is lost",
            move || !app.keep_quick_open(),
            move || app.toggle_quick_blur(),
        ))
        .child(dynamic(move || {
            if ui.recording.get() == Some(QUICK) {
                shortcuts::editor(ui, QUICK)
            } else {
                let record = move || ui.recording.set(Some(QUICK));
                row("Global shortcut").child(
                    button(app.quick_label(), false, record).label("Edit Quick Terminal shortcut"),
                )
            }
        }))
        .child(when(
            move || !app.quick_notice().is_empty(),
            move || {
                text(move || app.quick_notice())
                    .text_size(px(12.))
                    .text_color(paint(WARNING))
            },
        ))
        .child(quick_placement(app))
        .child(quick_style(ui))
}

fn quick_style(ui: Ui) -> View {
    use Visibility::*;
    section("Quick Terminal appearance")
        .child(segment(
            ui,
            "Style",
            [(false, "Match workspace"), (true, "Custom")],
            |s| &mut s.interface.quick.custom,
        ))
        .child(when(
            move || ui.settings.with(|s| s.interface.quick.custom),
            move || {
                let options = view()
                    .gap(px(6.))
                    .child(segment(
                        ui,
                        "Quick toolbar",
                        [(Always, "Always"), (Hover, "Hover"), (Hidden, "Hidden")],
                        |s| &mut s.interface.quick.toolbar,
                    ))
                    .child(segment(
                        ui,
                        "Quick panes",
                        [(false, "Comfortable"), (true, "Compact")],
                        |s| &mut s.interface.quick.compact,
                    ));
                if !apple_keys() {
                    return options;
                }
                options
                    .child(segment(
                        ui,
                        "Quick material",
                        [(false, "Classic"), (true, "Glass")],
                        |s| &mut s.interface.quick.glass,
                    ))
                    .child(when(
                        move || ui.settings.with(|s| s.interface.quick.glass),
                        move || {
                            step(ui, "Quick transparency", "%", (0, 70, 5), |s| {
                                &mut s.interface.quick.transparency
                            })
                        },
                    ))
            },
        ))
}

fn quick_placement(app: crate::tray::App) -> View {
    use crate::tray::QuickEdge::*;
    section("Quick Terminal window")
        .child(choices(
            "Pin to",
            [
                (Free, "Free"),
                (Top, "Top"),
                (Left, "Left"),
                (Bottom, "Bottom"),
                (Right, "Right"),
            ],
            move || app.quick_window().edge,
            move |edge| app.adjust_quick(|w| w.edge = edge),
        ))
        .child(when(
            move || app.quick_window().edge != Free,
            move || {
                view()
                    .gap(px(6.))
                    .child(choices(
                        "Display",
                        [(false, "Workspace"), (true, "Primary")],
                        move || app.quick_window().primary,
                        move |primary| app.adjust_quick(|w| w.primary = primary),
                    ))
                    .child(counter(
                        "Quick Terminal width",
                        "%",
                        (20, 100, 5),
                        move || app.quick_window().width,
                        move |width| app.adjust_quick(|w| w.width = width),
                    ))
                    .child(counter(
                        "Quick Terminal height",
                        "%",
                        (20, 100, 5),
                        move || app.quick_window().height,
                        move |height| app.adjust_quick(|w| w.height = height),
                    ))
                    .child(hint("Applies the next time you show Quick Terminal."))
            },
        ))
}

fn typography(ui: Ui) -> View {
    section("Typography")
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .py(px(6.))
                .child(
                    text(move || ui.font.with(|f| f.description()))
                        .text_size(px(13.))
                        .text_color(paint(TEXT))
                        .flex_1(),
                )
                .child(button("Change font…", false, move || {
                    ui.open(Panel::Font)
                })),
        )
        .child(step(ui, "Line spacing", " px", (0, 16, 1), |s| {
            &mut s.terminal.extra_leading
        }))
        .child(
            view()
                .bg(paint(BASE))
                .p(px(12.))
                .rounded(px(6.))
                .overflow_hidden()
                .child(
                    text("λ 0O1lI  { [ ( ) ] }  →  #!  ==  界  ✓\n$ mpx session ls")
                        .font_family(move || ui.font.with(|f| f.stack()))
                        .text_size(move || px(ui.font.with(|f| f.size as f32)))
                        .text_color(paint(TEXT)),
                ),
        )
        .child(crate::font::fallbacks(ui))
}

fn cursor(ui: Ui) -> View {
    use super::Blink;
    use Cursor::*;
    section("Cursor")
        .child(segment(
            ui,
            "Shape",
            [(Block, "Block"), (Bar, "Bar"), (Underline, "Underline")],
            |s| &mut s.cursor,
        ))
        .child(segment(
            ui,
            "Blink",
            [
                (Blink::Off, "Off"),
                (Blink::Slow, "Slow"),
                (Blink::Normal, "Normal"),
                (Blink::Fast, "Fast"),
                (Blink::Custom, "Custom"),
            ],
            |s| &mut s.terminal.blink,
        ))
        .child(when(
            move || ui.settings.with(|s| s.terminal.blink == Blink::Custom),
            move || {
                stepper(
                    "Blink interval",
                    move || {
                        format!(
                            "{} ms",
                            ui.settings.with(|s| s.terminal.blink_ms.clamp(100, 2000))
                        )
                    },
                    move |up| {
                        change(ui, |s| {
                            let ms = s.terminal.blink_ms.clamp(100, 2000);
                            s.terminal.blink_ms =
                                if up { ms + 50 } else { ms - 50 }.clamp(100, 2000);
                        })
                    },
                )
            },
        ))
        .child(toggle(ui, "Override program cursor", |s| {
            &mut s.terminal.force_cursor
        }))
}

fn selection(ui: Ui) -> View {
    section("Selection")
        .child(toggle(ui, "Copy on select", |s| {
            &mut s.terminal.copy_on_select
        }))
        .child(hint("Copy selected text when you release the mouse."))
}

fn cursor_appearance(ui: Ui) -> View {
    section("Cursor appearance")
        .child(step(ui, "Adjust thickness", " px", (1, 5, 1), |s| {
            &mut s.terminal.thickness
        }))
        .child(toggle(ui, "Rounded corners", |s| &mut s.terminal.rounded))
}

fn text_and_color(ui: Ui) -> View {
    section("Text and color")
        .child(toggle(ui, "Render bold", |s| {
            &mut s.terminal.rendering.bold
        }))
        .child(toggle(ui, "Render italic", |s| {
            &mut s.terminal.rendering.italic
        }))
        .child(toggle(ui, "Bold text uses bright colors", |s| {
            &mut s.terminal.rendering.bright_bold
        }))
        .child(toggle(ui, "Improve text contrast", |s| {
            &mut s.terminal.rendering.contrast
        }))
        .child(toggle(ui, "Force theme palette for text", |s| {
            &mut s.terminal.rendering.palette_only
        }))
}

fn keyboard(ui: Ui) -> View {
    section("Keyboard")
        .child(toggle(ui, "Show key sequence hints", |s| {
            &mut s.terminal.hints
        }))
        .child(when(apple_keys, move || {
            segment(
                ui,
                "Option key",
                [(false, "Special characters"), (true, "Alt")],
                |s| &mut s.terminal.option_as_alt,
            )
        }))
}

fn integrated_path_browser(ui: Ui) -> View {
    section("Integrated path browser")
        .child(switch(
            "Show recently used paths",
            move || ui.settings.with(|s| s.terminal.recent_paths),
            move || {
                let enable = !ui.settings.with_untracked(|s| s.terminal.recent_paths);
                if !enable {
                    ui.recent_paths.replace(Default::default());
                }
                change(ui, |s| s.terminal.recent_paths = enable);
            },
        ))
        .child(hint(
            "Remember paths for this host until you quit. Turn off to clear.",
        ))
}

fn titles(ui: Ui) -> View {
    section("Titles")
        .child(toggle(ui, "Prefer generated titles", |s| {
            &mut s.terminal.prefer_generated
        }))
        .child(hint("Prefer the foreground program for unnamed terminals."))
}

mod shortcuts;
fn local_defaults(ui: Ui) -> View {
    let saved = ui.startup.get_untracked();
    let folder = signal(saved.folder);
    let command = signal(saved.command);
    let feedback = signal("");
    let save = move || {
        feedback.set(
            match ui.save_startup(folder.get_untracked(), command.get_untracked()) {
                Ok(()) => "Saved for new local terminals.",
                Err(message) => message,
            },
        )
    };
    section("New Sessions")
        .child(hint(
            "Default folder for new sessions on Local. Leave blank for the server default.",
        ))
        .child(crate::dialogs::field("Default folder", folder, false, save))
        .child(section("Shell"))
        .child(hint(
            "New local terminals run this program. Leave blank for the login shell.",
        ))
        .child(hint(
            "Use a full path such as /bin/zsh -l. Quote arguments with spaces.",
        ))
        .child(crate::dialogs::field(
            "Startup command",
            command,
            false,
            save,
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(button("Save local defaults", true, save))
                .child(button("Use server defaults", false, move || {
                    folder.set(String::new());
                    command.set(String::new());
                    save();
                })),
        )
        .child(
            text(move || feedback.get())
                .text_size(px(12.))
                .text_color(paint(MUTED)),
        )
}

fn ssh_agent(ui: Ui) -> View {
    let path = signal(
        ui.startup
            .with_untracked(|prefs| prefs.agent_socket.clone()),
    );
    let feedback = signal("");
    let save = move || {
        feedback.set(match ui.save_agent(path.get_untracked()) {
            Ok(()) => "Saved. Reconnect to use the new agent.",
            Err(message) => message,
        })
    };
    section("SSH agent")
        .child(hint(
            "Use system SSH settings or choose a local agent for new connections.",
        ))
        .child(crate::dialogs::field("SSH agent socket", path, false, save))
        .child(
            view()
                .flex_row()
                .gap(px(6.))
                .child(button("Save SSH agent", true, save))
                .child(button("Use system SSH settings", false, move || {
                    path.set(String::new());
                    save();
                })),
        )
        .child(
            text(move || feedback.get())
                .text_size(px(12.))
                .text_color(paint(MUTED)),
        )
}

fn server(ui: Ui) -> View {
    let content = section("Local server");
    let Some(app) = ui.app else {
        return content.child(hint(
            "Open the desktop app to manage this computer’s server.",
        ));
    };
    content
        .child(hint(
            "These controls always manage this computer, including when you view an SSH host.",
        ))
        .child(app.server_settings())
}

fn hosts(ui: Ui) -> View {
    use mpx::rex::hosts::Profile;
    section("SSH")
        .child(hint("mpx uses your system SSH configuration."))
        .child(toggle(ui, "Show sessions from all hosts", |s| {
            &mut s.all_hosts
        }))
        .child(hint(
            "Opening the session picker will also check your saved hosts over SSH.",
        ))
        .child(dynamic(move || {
            let active = ui.host.get();
            let current = ui.connected();
            let mut row = view().flex_row().items_center().gap(px(8.));
            if !active.is_empty() {
                let status = if current { "Connected" } else { "Disconnected" };
                row = row
                    .child(
                        text(format!("{active} · {status}"))
                            .text_color(paint(TEXT))
                            .text_size(px(13.))
                            .flex_1()
                            .number_of_lines(1),
                    )
                    .child(
                        button(
                            if current { "Disconnect" } else { "Reconnect" },
                            false,
                            move || {
                                if current {
                                    ui.disconnect()
                                } else {
                                    ui.dismiss();
                                    ui.connect(ui.host.get_untracked(), true)
                                }
                            },
                        )
                        .disabled(move || !ui.pending.get().is_empty()),
                    );
            }
            row
        }))
        .child(each(
            move || {
                ui.profiles.with(|p| {
                    p.available()
                        .filter(|h| p.is_saved(&h.label))
                        .cloned()
                        .collect::<Vec<_>>()
                })
            },
            |p: &Profile| p.label.clone(),
            move |profile, _| {
                view()
                    .flex_row()
                    .gap(px(8.))
                    .items_center()
                    .child(icon("Host", MUTED, 16.))
                    .child(
                        text(move || profile.get().label)
                            .text_size(px(13.))
                            .flex_1()
                            .text_color(paint(TEXT)),
                    )
                    .child(when(
                        move || profile.get().label != ui.host.get(),
                        move || {
                            button("Connect", false, move || {
                                ui.dismiss();
                                ui.connect(profile.get_untracked().label, false)
                            })
                            .disabled(move || !ui.pending.get().is_empty())
                        },
                    ))
                    .child(button("Edit", false, move || {
                        ui.edit(profile.get_untracked().label)
                    }))
            },
        ))
        .child(
            view()
                .flex_row()
                .gap(px(8.))
                .pt(px(10.))
                .child(button("Add SSH host…", false, move || {
                    ui.open(Panel::AddHost)
                }))
                .child(button("Connect phone…", false, move || {
                    ui.open(Panel::Phone)
                })),
        )
}

fn notifications(ui: Ui) -> View {
    use super::NoticePosition::*;
    view()
        .gap(px(14.))
        .child(
            section("Activity")
                .child(segment(
                    ui,
                    "Group by",
                    [(true, "Priority"), (false, "Session")],
                    |s| &mut s.notifications.priority,
                ))
                .child(toggle(ui, "Show activity on tabs", |s| {
                    &mut s.notifications.tab_activity
                }))
                .child(toggle(ui, "Include panes without reports", |s| {
                    &mut s.notifications.include_idle
                }))
                .child(toggle(ui, "Show terminal messages in the workspace", |s| {
                    &mut s.notifications.reports
                }))
                .child(segment(
                    ui,
                    "Notification position",
                    [
                        (TopLeft, "↖"),
                        (TopCenter, "↑"),
                        (TopRight, "↗"),
                        (BottomLeft, "↙"),
                        (BottomCenter, "↓"),
                        (BottomRight, "↘"),
                    ],
                    |s| &mut s.notifications.position,
                )),
        )
        .child(
            section("Background alerts")
                .child(hint("For blocked, failed or finished programs in unseen tabs. Muted tabs stay quiet."))
                .child(toggle(ui, "Request attention in the background", |s| &mut s.notifications.attention))
                .child(when(apple_keys, move || {
                    view().gap(px(6.))
                        .child(toggle(ui, "Badge Dock icon", |s| &mut s.notifications.badge))
                        .child(toggle(ui, "Play sounds", |s| &mut s.notifications.sounds))
                        .child(when(move || ui.settings.with(|s| s.notifications.sounds), move || {
                            step(ui, "Sound volume", "%", (0, 100, 5), |s| &mut s.notifications.volume)
                        }))
                })),
        )
        .child(
            section("Show in Activity")
                .child(toggle(ui, "Working", |s| &mut s.notifications.working))
                .child(toggle(ui, "Blocked or paused", |s| {
                    &mut s.notifications.blocked
                }))
                .child(toggle(ui, "Errors", |s| &mut s.notifications.error))
                .child(toggle(ui, "Done tasks", |s| &mut s.notifications.done)),
        )
}

fn system_notifications(ui: Ui) -> View {
    use nsh_core::notifications::NotificationPermission;
    let busy = signal(false);
    let status = signal("");
    let opt_in = move |name, field: fn(&mut super::Notifications) -> &mut bool| {
        switch(
            name,
            move || *field(&mut ui.settings.get().notifications),
            move || {
                if *field(&mut ui.settings.get_untracked().notifications) {
                    change(ui, |s| *field(&mut s.notifications) = false);
                    status.set("");
                } else if !busy.get_untracked() {
                    busy.set(true);
                    status.set("Waiting for macOS…");
                    spawn(async move {
                        status.set(match request_notification_permission().await {
                            NotificationPermission::Granted => {
                                change(ui, |s| *field(&mut s.notifications) = true);
                                ""
                            }
                            NotificationPermission::Unavailable => {
                                "Use mpx.app to send notifications."
                            }
                            NotificationPermission::Denied => {
                                "Allow mpx in System Settings → Notifications."
                            }
                            NotificationPermission::Default => "Notifications are still off.",
                        });
                        busy.set(false);
                    });
                }
            },
        )
    };
    section("System Notifications")
        .child(hint(
            "Show local alerts when mpx is in the background. Muted tabs stay quiet.",
        ))
        .child(opt_in("Show system notifications", |p| &mut p.system))
        .child(opt_in("Terminal notifications", |p| &mut p.terminal))
        .child(hint(
            "Terminal notifications come from programs using OSC 9 or OSC 777.",
        ))
        .child(when(
            move || {
                ui.settings
                    .with(|s| s.notifications.system || s.notifications.terminal)
            },
            move || {
                view()
                    .child(toggle(ui, "Show message previews", |s| {
                        &mut s.notifications.previews
                    }))
                    .child(hint(
                        "Previews can expose terminal messages on your lock screen.",
                    ))
            },
        ))
        .child(
            text(move || status.get())
                .text_size(px(12.))
                .text_color(paint(MUTED)),
        )
}

fn general(ui: Ui) -> View {
    use crate::commands::Action;
    let mut content = section("Startup");
    if let Some(tray) = crate::tray::controls() {
        content = content.child(tray);
    } else {
        content = content.child(hint(
            "Open the menu bar app to manage login and background launch.",
        ));
    }
    let feedback = signal(String::new());
    view()
        .gap(px(15.))
        .child(
            section("App version").child(row(concat!("mpx ", env!("CARGO_PKG_VERSION"))).child(
                button("Copy version", false, move || Action::CopyVersion.run(ui)),
            )),
        )
        .child(content)
        .child(
            section("Configuration")
                .child(hint("Reload the desktop settings saved on this device."))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .child(button("Copy settings folder", false, move || {
                            Action::CopySettingsPath.run(ui)
                        }))
                        .child(button("Reload settings", false, move || {
                            feedback.set(match ui.reload_settings() {
                                Ok(()) => "Desktop settings reloaded.".into(),
                                Err(reason) => reason,
                            });
                        })),
                )
                .child(
                    text(move || feedback.get())
                        .text_size(px(12.))
                        .text_color(paint(MUTED)),
                ),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    General,
    Integrations,
    Server,
    Interface,
    Themes,
    Terminal,
    Shortcuts,
    Hosts,
    Notifications,
}

impl Page {
    fn label(self) -> &'static str {
        use Page::*;
        match self {
            Notifications => "Notifications",
            General => "General",
            Server => "Server",
            Integrations => "Integrations",
            Interface => "Interface",
            Themes => "Themes",
            Terminal => "Terminal",
            Shortcuts => "Shortcuts",
            Hosts => "Remote Hosts",
        }
    }
}

pub(crate) fn dialog(ui: Ui, initial: Page) -> impl IntoElement {
    use Page::*;
    let page = signal(initial);
    let narrow = signal(false);
    let mut nav = view().p(px(8.)).gap(px(3.));
    for (item, glyph) in [
        (General, "Settings"),
        (Integrations, "Package"),
        (Notifications, "Activity"),
        (Server, "Computer"),
        (Interface, "Sidebar"),
        (Themes, "Theme"),
        (Terminal, "Terminal"),
        (Shortcuts, "Command"),
        (Hosts, "Host"),
    ] {
        let selected =
            move || ui.settings_filter.with(|q| q.trim().is_empty()) && page.get() == item;
        nav = nav.child(
            view()
                .flex_row()
                .items_center()
                .gap(px(9.))
                .h(px(33.))
                .px(px(9.))
                .rounded(px(7.))
                .bg(move || ink(if selected() { ACTIVE } else { SIDEBAR }))
                .cursor_pointer()
                .label(item.label())
                .tooltip(text(item.label()))
                .hover(|s| s.bg(paint(HOVER)))
                .on_press(move || {
                    ui.recording.set(None);
                    ui.settings_filter.set(String::new());
                    page.set(item);
                })
                .child(icon(glyph, MUTED, 16.))
                .child(when(
                    move || !narrow.get(),
                    move || {
                        text(item.label())
                            .text_color(move || ink(if selected() { ACCENT } else { TEXT }))
                            .text_size(px(13.))
                    },
                )),
        );
    }
    view()
        .h(px(602.))
        .min_h(px(0.))
        .on_layout(move |b: &Bounds<Points>| narrow.set(b.size.width.0 < 580.))
        .child(
            view()
                .flex_row()
                .items_center()
                .px(px(16.))
                .h(px(56.))
                .gap(px(9.))
                .border_b_1()
                .border_color(paint(LINE))
                .child(
                    text("Settings")
                        .flex_1()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(paint(TEXT)),
                )
                .child(when(
                    move || ui.recording.get().is_none(),
                    move || {
                        view()
                            .w(move || px(if narrow.get() { 138. } else { 229. }))
                            .flex_shrink(1.)
                            .child(crate::dialogs::field(
                                "Search settings",
                                ui.settings_filter,
                                false,
                                || {},
                            ))
                    },
                ))
                .child(when(
                    move || {
                        ui.settings_filter.with(|s| !s.is_empty()) && ui.recording.get().is_none()
                    },
                    move || {
                        button("Clear", false, move || {
                            ui.settings_filter.set(String::new())
                        })
                    },
                ))
                .child(button("Done", true, move || ui.dismiss())),
        )
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .flex_row()
                .child(
                    view()
                        .w(move || px(if narrow.get() { 51. } else { 165. }))
                        .bg(paint(SIDEBAR))
                        .child(scroll().flex_1().child(nav)),
                )
                .child(view().min_w(px(0.)).flex_1().child(dynamic(move || {
                    let selected = page.get();
                    let query = ui.settings_filter.get();
                    scroll().label("Settings content").flex_1().child(
                        view()
                            .p(px(19.))
                            .gap(px(16.))
                            .child(
                                text(if query.trim().is_empty() {
                                    selected.label()
                                } else {
                                    "Search results"
                                })
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(15.))
                                .text_color(paint(TEXT)),
                            )
                            .child(catalog::body(ui, selected, &query)),
                    )
                }))),
        )
}

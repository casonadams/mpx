//! Point a phone at the same private Unix socket as the local workspace.
use crate::{controls::*, dialogs::field, state::Ui};
use mpx::rex::remote::Endpoint;
use nsh_core::prelude::*;

pub fn dialog(ui: Ui) -> impl IntoElement {
    let panel = view().p(px(20.)).gap(px(13.)).child(
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                text("Connect phone over SSH")
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(18.))
                    .text_color(paint(TEXT)),
            )
            .child(action("Close", "Close phone setup", move || ui.dismiss())),
    );
    let local = ui.board.with_untracked(|b| b.local_listener.clone());
    let Some(endpoint) = local.filter(|_| ui.connected()) else {
        let hint = if cfg!(unix) {
            "Connect to Local to share this computer’s server. For a remote workspace, run mpx server status on the SSH host."
        } else {
            "Use a macOS or Linux SSH host. Run mpx server status there for its Rex address."
        };
        return panel
            .child(text(hint).text_color(paint(TEXT)).text_size(px(14.)))
            .child(button("Done", false, move || ui.dismiss()))
            .into_element();
    };
    #[cfg(unix)]
    let initial = ui.options.with(|opts| (opts.ssh_target)());
    #[cfg(not(unix))]
    let initial = String::new();
    let target = signal(initial.clone());
    let copied = signal(None::<String>);
    let rows = connection_rows(ui, endpoint.clone(), initial, copied);
    let address = computed(move || endpoint.phone_address(&target.get()).map_err(|e| e.message));
    let copy = move || {
        if let Ok(uri) = address.get_untracked() {
            copy_uri(uri, copied);
        }
    };
    effect(move || {
        target.get();
        copied.set(None);
    });
    let setup = if cfg!(target_os = "macos") {
        "Enable Remote Login for this account. Use an SSH address your phone can reach."
    } else {
        "Enable SSH for this account. Use an SSH address your phone can reach."
    };
    scroll().min_h(px(0.)).child(panel
        .child(text(setup).text_size(px(14.)).text_color(paint(TEXT)))
        .child(text("In Rex on iPhone or iPad, choose Add Remote Host and paste a full SSH address. This device’s socket only works here.")
            .text_size(px(14.)).text_color(paint(TEXT)))
        .child(rows)
        .child(text("Custom SSH address").text_color(paint(TEXT)).text_size(px(13.)))
        .child(field("user@host or user@host:port", target, false, copy))
        .child(view().bg(paint(BASE)).rounded(px(7.)).p(px(12.)).selectable(true)
            .child(text(move || address.get().unwrap_or_else(|error| error))
                .text_color(move || ink(if address.with(Result::is_ok) { ACCENT } else { DANGER }))
                .text_size(px(14.))))
        .child(text("Verify the SSH host key before signing in. Keep the server running. A login without the path can open a different server.")
            .text_color(paint(MUTED)).text_size(px(13.)))
        .child(view().flex_row().gap(px(9.)).items_center()
            .child(text(move || copied.get().unwrap_or_default()).text_size(px(13.)).text_color(paint(MUTED)).flex_1())
            .child(button("Done", false, move || ui.dismiss()))
            .child(when(move || address.with(Result::is_ok), move || button("Copy address", true, copy)))))
        .into_element()
}

fn connection_rows(
    _ui: Ui,
    endpoint: Endpoint,
    login: String,
    copied: Signal<Option<String>>,
) -> impl IntoElement {
    let tailnet = signal(Vec::new());
    #[cfg(unix)]
    {
        let lookup = _ui.options.with(|opts| opts.tailnet_lookup);
        spawn(async move {
            if let Ok(ips) = crate::state::runtime().spawn(lookup()).await {
                tailnet.set(ips);
            }
        });
    }
    dynamic(move || {
        let mut rows = view().gap(px(7.));
        for entry in tailnet.with(|ips| endpoint.connection_addresses(&login, ips)) {
            let uri = entry.uri;
            rows = rows.child(
                view()
                    .gap(px(3.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(text(entry.label).text_color(paint(TEXT)).text_size(px(13.)))
                            .child(button(format!("Copy {}", entry.label), false, {
                                let uri = uri.clone();
                                move || copy_uri(uri.clone(), copied)
                            })),
                    )
                    .child(
                        text(uri)
                            .selectable(true)
                            .text_color(paint(ACCENT))
                            .text_size(px(13.)),
                    ),
            );
        }
        rows
    })
}

fn copy_uri(uri: String, copied: Signal<Option<String>>) {
    let request = set_clipboard(uri);
    spawn(async move {
        let status = if matches!(request.await, ClipboardWrite::Failed) {
            "Clipboard unavailable"
        } else {
            "Copied"
        };
        copied.set(Some(status.into()));
    });
}

//! Point a phone at the same private Unix socket as the local workspace.
use crate::{controls::*, dialogs::field, state::Ui};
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
    let target = signal(initial);
    let address = computed(move || endpoint.phone_address(&target.get()).map_err(|e| e.message));
    let copied = signal(None::<String>);
    let copy = move || {
        if let Ok(uri) = address.get_untracked() {
            let request = set_clipboard(uri.clone());
            spawn(async move {
                if matches!(request.await, ClipboardWrite::Failed) {
                    copied.set(Some("Clipboard unavailable".into()));
                } else if address.get_untracked() == Ok(uri) {
                    copied.set(Some("Copied".into()));
                }
            });
        }
    };
    effect(move || {
        target.get();
        copied.set(None);
    });
    let setup = if cfg!(target_os = "macos") {
        "Use a Mac with Remote Login enabled for this account. Enter a host name or IP address your phone can reach."
    } else {
        "Use an SSH login for this account. Enter a host name or IP address your phone can reach."
    };
    panel
        .child(text(setup).text_size(px(14.)).text_color(paint(TEXT)))
        .child(field("user@host or user@host:port", target, false, copy))
        .child(text("In Rex on iPhone or iPad, choose Add Remote Host and paste the full address, including the socket path.")
            .text_size(px(14.)).text_color(paint(TEXT)))
        .child(view().bg(paint(BASE)).rounded(px(7.)).p(px(12.)).selectable(true)
            .child(text(move || address.get().unwrap_or_else(|error| error))
                .text_color(move || ink(if address.with(Result::is_ok) { ACCENT } else { DANGER }))
                .text_size(px(14.))))
        .child(text("Verify the SSH host key before signing in. Keep the server running. A login without the path can open a different server.")
            .text_color(paint(MUTED)).text_size(px(13.)))
        .child(view().flex_row().gap(px(9.)).items_center()
            .child(text(move || copied.get().unwrap_or_default()).text_size(px(13.)).text_color(paint(MUTED)).flex_1())
            .child(button("Done", false, move || ui.dismiss()))
            .child(when(move || address.with(Result::is_ok), move || button("Copy address", true, copy))))
        .into_element()
}

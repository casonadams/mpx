//! Uploads originate from a native picker, drop, or clipboard action.
//! Dismissing the review drops the pending file handles and transfer.
use super::*;
use mpx::rex::workspace::Upload;
use nsh_core::file_dialog::OpenDialog;

pub(super) fn dialog(ui: Ui) -> impl IntoElement {
    let files = stored(None::<Upload>);
    let rows = signal(Vec::<(String, u64)>::new());
    let error = signal(String::new());
    let sending = signal(false);
    use crate::state::UploadSource;
    let source = ui.upload_source.replace(None);
    let picker = source
        .is_none()
        .then(|| pick_paths(OpenDialog::files().multiple(true).button_label("Review")));
    spawn(async move {
        let runtime = crate::state::runtime();
        let load = match source {
            Some(UploadSource::Drop(uris)) => {
                runtime.spawn_blocking(move || Upload::dropped(&uris))
            }
            Some(UploadSource::Clipboard(image)) => {
                runtime.spawn_blocking(move || Upload::clipboard_image(&image))
            }
            None => match picker.expect("picker for a native selection").await {
                Ok(Some(paths)) if !paths.is_empty() => {
                    runtime.spawn_blocking(move || Upload::prepare(paths))
                }
                Ok(_) => return ui.dismiss(),
                Err(e) => return error.set(e),
            },
        };
        match load.await {
            Ok(Ok(upload)) => {
                rows.set(upload.files().map(|(p, n)| (p.to_owned(), n)).collect());
                files.replace(Some(upload));
            }
            Ok(Err(e)) => error.set(e.message),
            Err(_) => error.set("Could not read the selection.".into()),
        }
    });
    let confirm = move || {
        if ui.panel.get_untracked() != Panel::Upload || !ui.review_current() {
            return;
        }
        let (Some(block), Some(tx)) = (ui.block(), ui.sender.get_untracked()) else {
            return;
        };
        let Some(upload) = files.replace(None) else {
            return;
        };
        let session = ui.session();
        sending.set(true);
        spawn(async move {
            match upload.send(tx, session, block).await {
                Ok(()) => ui.dismiss(),
                Err(e) => {
                    error.set(
                        e.message
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(240)
                            .collect(),
                    );
                    sending.set(false);
                }
            }
        });
    };
    let target = ui.board.with_untracked(|b| {
        let session = b.selected().map_or("", |s| &s.label);
        let name = b.focused().map_or("", |p| &p.item.label);
        format!("{}  ›  {session}  ›  {name}", ui.host.get_untracked())
    });
    let selection = dynamic(move || {
        let mut list = view().gap(px(7.));
        for (path, bytes) in rows.get() {
            list = list.child(
                view()
                    .p(px(9.))
                    .rounded(px(8.))
                    .gap(px(4.))
                    .bg(paint(BASE))
                    .child(text(path).text_size(px(13.)).text_color(paint(TEXT)))
                    .child(
                        text(format!("{bytes} bytes"))
                            .text_size(px(12.))
                            .text_color(paint(MUTED)),
                    ),
            );
        }
        list
    });
    let summary = move || {
        if sending.get() {
            return "Uploading…".to_string();
        }
        rows.with(|v| match v.len() {
            0 => String::new(),
            1 => "1 file".into(),
            n => format!("{n} files"),
        })
    };
    let buttons = view()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .child(
            text(summary)
                .text_color(paint(MUTED))
                .text_size(px(12.))
                .flex_1(),
        )
        .child(button("Cancel", false, move || ui.dismiss()))
        .child(
            button("Upload and insert", true, confirm).disabled(move || {
                rows.with(Vec::is_empty) || sending.get() || !error.get().is_empty()
            }),
        );
    let hint = "Upload copies to this host and paste their quoted paths into the terminal. Press Return when you’re ready.";
    view()
        .p(px(20.))
        .gap(px(12.))
        .min_h(px(0.))
        .child(
            text("Insert File")
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(TEXT)),
        )
        .child(text(target).text_size(px(14.)).text_color(paint(TEXT)))
        .child(text(hint).text_size(px(13.)).text_color(paint(MUTED)))
        .child(
            scroll()
                .max_h(px(240.))
                .min_h(px(0.))
                .flex_shrink(1.)
                .child(selection),
        )
        .child(when(
            move || !error.get().is_empty(),
            move || {
                text(move || error.get())
                    .text_size(px(13.))
                    .text_color(paint(DANGER))
            },
        ))
        .child(buttons)
}

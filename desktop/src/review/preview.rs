//! Quick Look reads only visible terminal cells. Finding a path does not
//! stat it, and a path printed over SSH never refers to a local document.
use super::*;
use mpx::rex::workspace::Link;
use std::{collections::HashSet, path::Path, sync::LazyLock};

fn valid(value: &str, local: bool) -> bool {
    if let Some(relative) = value.strip_prefix('/') {
        return local
            && value.len() <= 1024
            && displayable_path(value)
            && !value.contains('\\')
            && relative.split('/').all(|s| !matches!(s, "" | "." | ".."));
    }
    value.len() <= 2048
        && (value.starts_with("https://") || value.starts_with("http://"))
        && Link::parse(value).is_ok()
}

/// Visible HTTP(S) targets and, for a local listener, absolute paths.
/// Treat an OSC 8 caption as a label, never as a second destination.
pub fn targets(grid: &Grid, top: usize, rows: u16, columns: u16, local: bool) -> Vec<String> {
    static TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?:^|[\s(\[<])(?:"(/[^"]+)"|'(/[^']+)'|((?:https?://|/)[^\s<>"']+))"#)
            .unwrap()
    });
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut links = HashSet::new();
    let mut add = |target: &str| {
        if seen.len() < 100 && valid(target, local) && seen.insert(target.to_owned()) {
            items.push(target.to_owned());
        }
    };
    let mut line = String::new();
    for y in top..top.saturating_add(usize::from(rows)) {
        let Some(cells) = grid.line_cells(y) else {
            break;
        };
        for cell in cells.iter().take(usize::from(columns)) {
            if cell.style.conceal {
                line.push(' ');
            } else if let Some(id) = cell.style.link {
                if links.insert(id) {
                    id.with_body(|s| {
                        if let Some((_, url)) = s.split_once(';') {
                            add(url)
                        }
                    });
                }
                line.push(' ');
            } else {
                cell.push_text(&mut line);
            }
        }
        if grid.line_wrapped(y) && grid.cols <= usize::from(columns) {
            continue;
        }
        for groups in TOKEN.captures_iter(&line) {
            if let Some(quoted) = groups.get(1).or_else(|| groups.get(2)) {
                add(quoted.as_str());
            } else {
                add(groups[3].trim_end_matches(['.', ',', ')', ']', ';', ':']));
            }
        }
        line.clear();
    }
    items
}

/// Resolve a confirmed item only. Quick Look receives a path as one
/// argument, never shell text. Web locations live until the preview closes.
pub fn prepare(value: &str, local: bool, temp: &Path) -> Result<Prepared, &'static str> {
    if !valid(value, local) {
        return Err("Choose a web link or an absolute local path.");
    }
    if value.starts_with('/') {
        let path = Path::new(value);
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err("Choose a regular file on this Mac.");
        }
        return Ok(Prepared::Document(path.into()));
    }
    let message = "Could not prepare a web preview.";
    let mut file = tempfile::Builder::new()
        .suffix(".webloc")
        .tempfile_in(temp)
        .map_err(|_| message)?;
    let location = std::collections::BTreeMap::from([("URL", value)]);
    plist::to_writer_xml(file.as_file_mut(), &location).map_err(|_| message)?;
    Ok(Prepared::Location(file))
}

pub enum Prepared {
    Document(std::path::PathBuf),
    Location(tempfile::NamedTempFile),
}

impl Prepared {
    pub fn path(&self) -> &Path {
        match self {
            Self::Document(path) => path,
            Self::Location(temp) => temp.path(),
        }
    }
}

async fn show(value: String, local: bool) -> Result<(), &'static str> {
    use std::process::Stdio;
    let item = tokio::task::spawn_blocking(move || prepare(&value, local, &std::env::temp_dir()))
        .await
        .map_err(|_| "Could not prepare a preview.")??;
    let status = tokio::process::Command::new("/usr/bin/qlmanage")
        .arg("-p")
        .arg(item.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await;
    if status.is_ok_and(|s| s.success()) {
        Ok(())
    } else {
        Err("Quick Look could not preview this item.")
    }
}

pub(crate) fn dialog(ui: Ui) -> impl IntoElement {
    let target = ui.address.get_untracked();
    let file = target.starts_with('/');
    let accept = move || {
        if ui.panel.get_untracked() != Panel::Preview || !ui.review_current() {
            return;
        }
        let value = ui.address.get_untracked();
        let local = ui.board.with_untracked(|b| b.local_listener.is_some());
        ui.dismiss();
        ui.root.run(move || {
            spawn(async move {
                if let Err(e) = crate::state::runtime()
                    .spawn(show(value, local))
                    .await
                    .unwrap_or(Err("Quick Look failed."))
                {
                    ui.error.set(e.into());
                }
            });
        });
    };
    view()
        .p(px(20.))
        .gap(px(12.))
        .child(
            text("Quick Look")
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(TEXT)),
        )
        .child(
            text(if file {
                "Preview this file on your Mac?"
            } else {
                "Preview this web link? Quick Look may contact the site."
            })
            .text_color(paint(TEXT)),
        )
        .child(
            scroll().max_h(px(180.)).child(
                text(
                    target
                        .chars()
                        .collect::<Vec<_>>()
                        .chunks(36)
                        .map(|s| s.iter().collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
                .text_size(px(13.))
                .text_color(paint(ACCENT)),
            ),
        )
        .child(
            view()
                .flex_row()
                .gap(px(8.))
                .child(view().flex_1())
                .child(button("Cancel", false, move || ui.dismiss()))
                .child(button("Preview", true, accept)),
        )
}

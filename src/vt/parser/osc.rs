use super::screen::Alert;
use super::{Report, VtHandler};
use crate::vt::grid::ShellMark;

impl VtHandler {
    pub(super) fn handle_osc(&mut self, params: &[&[u8]], bell_terminated: bool) {
        if self.theme.is_some() && self.color_osc(params, bell_terminated) {
            return;
        }
        self.metadata.update(params);
        match params {
            [b"0" | b"2", rest @ ..] => {
                let title = join_osc(rest);
                if title.len() <= 4096 && !title.contains(char::is_control) {
                    self.report(|| Report::Title(title.clone()));
                }
                self.title = Some(title);
            }
            [b"7", rest @ ..] => {
                if self.reports.is_some() {
                    let pwd = join_osc(rest);
                    if pwd == self.metadata.pwd {
                        self.report(|| Report::Directory(pwd));
                    }
                }
            }
            [b"133", b"A", ..] => {
                self.report(|| Report::Prompt);
                self.grid.mark_shell(ShellMark::Prompt);
            }
            [b"7501", b"?"] if self.reports.is_some() => {
                self.responses.push(b"\x1b]7501;?\x1b\\".to_vec());
            }
            [b"7501", body] if body.len() + 9 - usize::from(bell_terminated) <= 4096 => {
                self.report(|| Report::Status(body.to_vec()));
            }
            [b"7577", body] if body.len() <= 16 * 1024 => {
                self.report(|| Report::Resume(body.to_vec()));
            }
            [b"133", b"C", ..] => self.grid.mark_shell(ShellMark::Output),
            [b"8", rest @ ..] => self.set_hyperlink(rest),
            // OSC 9;4 is ConEmu/Windows Terminal progress reporting, not a notification.
            [b"9", b"4", mode, args @ ..] => self.report(|| progress(mode, args)),
            [b"9", rest @ ..] => {
                let text = join_osc(rest);
                self.report(|| Report::Notification {
                    title: String::new(),
                    body: text.clone(),
                });
                self.push_notify(text);
            }
            [b"777", b"notify", title, body @ ..] => {
                let title = String::from_utf8_lossy(title).into_owned();
                let body = join_osc(body);
                self.report(|| Report::Notification {
                    title: title.clone(),
                    body: body.clone(),
                });
                let text = if body.is_empty() {
                    title
                } else {
                    format!("{title}: {body}")
                };
                self.push_notify(text);
            }
            // Respond to background color query
            [b"11", b"?", ..] => {
                let bg = self.bg_color.as_deref().unwrap_or("rgb:0000/0000/0000");
                self.responses
                    .push(format!("\x1b]11;{bg}\x1b\\").into_bytes());
            }
            // Background color set: save for queries and pass through
            [b"11", color, ..] => {
                self.bg_color = Some(String::from_utf8_lossy(color).into_owned());
                self.passthroughs.push(format_osc(params, bell_terminated));
            }
            // Palette (4), Foreground (10), Cursor (12), Clipboard (52), Resets (104, 110, 111, 112)
            [b"52", .., b"?"] => {}
            [b"52", b"c" | b"", data] if data.len() <= 1024 * 1024 => {
                self.report(|| Report::Clipboard(data.to_vec()));
                self.passthroughs.push(format_osc(params, bell_terminated));
            }
            [
                b"4" | b"10" | b"12" | b"52" | b"104" | b"110" | b"111" | b"112",
                ..,
            ] => {
                if params[0] == b"111" {
                    self.bg_color = None;
                }
                self.passthroughs.push(format_osc(params, bell_terminated));
            }
            // iTerm2 custom sequences (e.g. OSC Pg... for colors)
            [first, ..] if first.starts_with(b"P") => {
                self.passthroughs.push(format_osc(params, bell_terminated));
            }
            _ => {}
        }
    }

    /// OSC 8: the text printed from now links to `rest` (`params;uri`); an empty URI ends the link.
    fn set_hyperlink(&mut self, rest: &[&[u8]]) {
        let uri_empty = rest.get(1).is_none_or(|uri| uri.is_empty());
        self.grid.current_style.link = if uri_empty {
            None
        } else {
            (self.hyperlink)(&join_osc(rest))
        };
    }

    fn push_notify(&mut self, text: String) {
        if !text.is_empty() {
            self.raise(Alert::Notify(text));
        }
    }
}

fn progress(mode: &[u8], args: &[&[u8]]) -> Report {
    let state = match mode {
        b"0" => "remove",
        b"1" => "set",
        b"2" => "error",
        b"3" => "indeterminate",
        b"4" => "pause",
        _ => {
            return Report::Notification {
                title: String::new(),
                body: format!("4;{};{}", String::from_utf8_lossy(mode), join_osc(args)),
            };
        }
    };
    let percent = match (mode, args.first()) {
        (b"0" | b"3", _) => None,
        (b"1", None) => Some(0),
        (_, Some(raw)) => std::str::from_utf8(raw)
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .map(|n| n.min(100) as u8),
        _ => None,
    };
    Report::Progress { state, percent }
}

fn format_osc(params: &[&[u8]], bell_terminated: bool) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    buf.extend_from_slice(b"\x1b]");
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            buf.push(b';');
        }
        buf.extend_from_slice(p);
    }
    if bell_terminated {
        buf.push(0x07);
    } else {
        buf.extend_from_slice(b"\x1b\\");
    }
    buf
}

pub(super) fn join_osc(parts: &[&[u8]]) -> String {
    parts
        .iter()
        .map(|part| {
            String::from_utf8_lossy(part)
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(";")
}

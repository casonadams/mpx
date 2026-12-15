//! Human-readable output from the same responses used for JSON. Treat
//! labels, descriptions and server metadata as untrusted terminal text.
mod details;
use super::{Args, Error, Result, pretty};
pub use details::inspection;
pub(super) use details::status;
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use unicode_width::UnicodeWidthStr;

pub(super) fn clean(s: &str) -> String {
    s.chars().filter(|ch| !ch.is_control()).collect()
}

fn value(v: &Value) -> String {
    match v {
        Value::String(s) => clean(s),
        Value::Bool(_) | Value::Number(_) => v.to_string(),
        _ => "-".into(),
    }
}

pub(super) fn id(v: &Value, short: bool) -> String {
    let s = value(v);
    if short {
        s.get(s.len().saturating_sub(6)..).unwrap_or(&s).to_owned()
    } else {
        s
    }
}

fn headers(s: &str) -> Vec<String> {
    s.split('|').map(String::from).collect()
}

pub(super) fn table(rows: Vec<Vec<String>>) -> String {
    let mut widths = vec![0; rows.first().map_or(0, Vec::len)];
    for row in &rows {
        for (column, width) in row.iter().zip(&mut widths) {
            // One long remote label must not add megabytes to every row.
            *width = (*width).max(column.width().min(128));
        }
    }
    let mut text = String::new();
    for row in rows {
        let mut spaces = 0;
        for (field, width) in row.iter().zip(&widths) {
            text.extend(std::iter::repeat_n(' ', spaces));
            text.push_str(field);
            spaces = width.saturating_sub(field.width()) + 2;
        }
        text.truncate(text.trim_end_matches(' ').len());
        text.push('\n');
    }
    text
}

fn blocks(window: &Value) -> impl Iterator<Item = &Value> {
    window["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|layer| layer["blocks"].as_array().into_iter().flatten())
}

fn principal(p: &Value) -> String {
    format!("{} over {}", value(&p["display"]), value(&p["transport"]))
}

fn name(info: &Value) -> String {
    ["name", "version"]
        .iter()
        .filter_map(|&key| info[key].as_str())
        .map(clean)
        .collect::<Vec<_>>()
        .join(" ")
}

fn age(client: &Value, now: OffsetDateTime) -> String {
    let Some(at) = client["connected_at"]
        .as_str()
        .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
    else {
        return "-".into();
    };
    let seconds = (now - at).whole_seconds().max(0);
    let (unit, suffix) = match seconds {
        0..=59 => (1, "s"),
        60..=3599 => (60, "m"),
        3600..=86399 => (3600, "h"),
        _ => (86400, "d"),
    };
    format!("{}{suffix} ago", seconds / unit)
}

pub fn listing(kind: &str, result: &Value, a: &Args, now: OffsetDateTime) -> Result<String> {
    let (collection, header) = match kind {
        "session" => ("sessions", "LABEL|ID"),
        "window" => ("windows", "#|LABEL|ID|BLOCKS|ACTIVE"),
        "block" => ("blocks", "WINDOW|ID|FLAVOR|LABEL|PLACEMENT|OWNER"),
        "client" => ("clients", "LABEL|CLIENT|KIND|PRINCIPAL|AGE|ID"),
        _ => return Err(Error::bad("unknown resource")),
    };
    let quiet = a.flag("quiet");
    let all = !quiet
        && result["session_count"].as_u64().is_some_and(|n| n > 1)
        && matches!(kind, "window" | "block");
    let short = !quiet && a.enabled("short");
    let key = format!("{kind}_id");
    let mut rows = Vec::new();
    if !quiet {
        let mut h = headers(header);
        if all {
            h.insert(0, "SESSION".into());
        }
        rows.push(h);
    }
    for (index, row) in result[collection]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let ident = id(&row[&key], short);
        if quiet {
            rows.push(vec![ident]);
            continue;
        }
        let label = value(&row["label"]);
        let mut fields = match kind {
            "session" => vec![label, ident],
            "window" => {
                let active = row["active"]
                    .as_bool()
                    .unwrap_or(row["window_id"] == result["active_window_id"]);
                vec![
                    row["ordinal"]
                        .as_u64()
                        .unwrap_or(index as u64 + 1)
                        .to_string(),
                    label,
                    ident,
                    blocks(row).count().to_string(),
                    if active { "*".into() } else { String::new() },
                ]
            }
            "block" => vec![
                value(&row["window_number"]),
                ident,
                value(&row["flavor"]),
                label,
                value(&row["placement"]),
                id(&row["owner_client_id"], short),
            ],
            _ => {
                let info = &row["info"];
                let mut who = principal(&row["principal"]);
                if row["client_id"] == result["current_client_id"] {
                    who.push_str(" (you)")
                }
                vec![
                    clean(info["label"].as_str().unwrap_or_default()),
                    name(info),
                    value(&info["kind"]),
                    who,
                    age(row, now),
                    ident,
                ]
            }
        };
        if all {
            fields.insert(0, value(&row["session_label"]));
        }
        rows.push(fields);
    }
    Ok(table(rows))
}

pub(super) fn list(kind: &str, result: Value, a: &Args) -> Result<i32> {
    if a.flag("json") {
        pretty(&result)?
    } else {
        print!("{}", listing(kind, &result, a, OffsetDateTime::now_utc())?)
    }
    Ok(0)
}

pub(super) fn inspect(kind: &str, result: Value, a: &Args) -> Result<i32> {
    if a.flag("json") {
        pretty(&result)?
    } else {
        print!("{}", inspection(kind, &result, OffsetDateTime::now_utc())?)
    }
    Ok(0)
}

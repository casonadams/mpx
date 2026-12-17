//! Read walh-shell's color definitions directly. A TOML file can contain
//! either a single scheme or two independent light and dark tables.
use super::{Colors, Imported, Saved, rgb};
use toml::{Table, Value};

pub(super) fn parse(bytes: &[u8], stem: &str) -> Result<Vec<Saved>, &'static str> {
    let doc: Table = toml::from_slice(bytes).map_err(|_| "Invalid TOML theme.")?;
    let name = doc.get("name").and_then(Value::as_str).unwrap_or(stem);
    let mut themes = Vec::new();
    for mode in ["light", "dark"] {
        let Some(value) = doc.get(mode) else { continue };
        let table = value
            .as_table()
            .ok_or("Expected a light or dark color table.")?;
        let palette = palette(table)?;
        if palette.dark() != (mode == "dark") {
            return Err("The light and dark sections must match their background colors.");
        }
        let fallback = format!("{name}-{mode}");
        let slug = table
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or(&fallback);
        themes.push(Saved::imported(slug, palette));
    }
    if themes.is_empty() {
        themes.push(Saved::imported(name, palette(&doc)?));
    }
    Ok(themes)
}

fn palette(table: &Table) -> Result<Imported, &'static str> {
    let mut colors = Colors::new();
    for (key, value) in table {
        let slot = match key.as_str() {
            "background" | "foreground" | "cursor-color" | "selection-background" => key.clone(),
            _ => {
                let Some(index) = key.strip_prefix("color") else {
                    continue;
                };
                if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                index
                    .parse::<u8>()
                    .map_err(|_| "Palette entries range from 0 to 255.")?
                    .to_string()
            }
        };
        let value = value.as_str().ok_or("Use quoted RGB colors in TOML.")?;
        colors.insert(slot, rgb(value)?);
    }
    Imported::from_colors(colors)
}

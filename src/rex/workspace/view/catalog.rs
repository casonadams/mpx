//! The sidebar uses completion results, never background attachments.
//! Ignore duplicate completion forms, detached blocks and unknown sessions.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    pub windows: Vec<Item>,
    pub locations: Vec<Location>,
}

impl Board {
    pub fn tabs(&self, session: &str) -> (&[Item], &[Location]) {
        if session == self.identity.session {
            (&self.windows, &self.locations)
        } else {
            self.catalog
                .get(session)
                .map_or((&[], &[]), |s| (&s.windows, &s.locations))
        }
    }

    /// Replace a complete index atomically. IDs in this list are hints
    /// for switching sessions, never a substitute for the attached view.
    pub fn index_targets(&mut self, reply: &Value) -> Result<bool> {
        let rows = reply["completions"]
            .as_array()
            .filter(|r| r.len() <= 20480)
            .ok_or_else(|| Error::bad("invalid workspace index"))?;
        let known = self
            .sessions
            .iter()
            .map(|s| s.id.as_str())
            .collect::<HashSet<_>>();
        let targets = |kind: &'static str, form: &'static str| {
            rows.iter()
                .filter(move |v| v["form"] == form)
                .map(|v| &v["target"])
                .filter(move |t| t["kind"] == kind)
                .filter(|t| t["session_id"].as_str().is_some_and(|s| known.contains(s)))
        };
        let mut map = BTreeMap::<String, Overview>::new();
        let mut seen = HashSet::new();
        for tab in targets("window", "ordinal") {
            let sid = identifier(tab, "session_id")?;
            let entry = item(tab, "window_id")?;
            if !seen.insert((sid.clone(), entry.id.clone())) || seen.len() > 4096 {
                return Err(Error::bad("invalid indexed tabs"));
            }
            map.entry(sid).or_default().windows.push(entry);
        }
        let mut blocks = HashSet::new();
        for block in targets("block", "id").filter(|b| b["window_id"].is_string()) {
            let sid = identifier(block, "session_id")?;
            let window = identifier(block, "window_id")?;
            if !seen.contains(&(sid.clone(), window.clone())) {
                continue;
            }
            let entry = item(block, "block_id")?;
            if !blocks.insert((sid.clone(), entry.id.clone())) || blocks.len() > 4096 {
                return Err(Error::bad("invalid indexed panes"));
            }
            map.entry(sid).or_default().locations.push(Location {
                window,
                item: entry,
            });
        }
        if *self.catalog == map {
            return Ok(false);
        }
        self.catalog = map.into();
        Ok(true)
    }
}

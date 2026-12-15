//! Local, text-only Lua imports. Neither a client script nor the working
//! directory of a server request can nominate a directory to search.
use super::{MAX_MESSAGE, Machine, Result};
use mlua::{ChunkMode, Error};
use std::{fs::File, io::Read, path::Path};

impl Machine {
    /// Enable sibling modules for a file we are already loading locally.
    /// The loader only compiles a chunk. Lua runs it on the calling thread
    /// so its instructions count against the same budget as the main file.
    pub fn from_file(
        context: &serde_json::Value,
        cli: bool,
        path: &Path,
        size: usize,
    ) -> Result<Self> {
        let machine = Self::new(context, cli)?;
        let folder = path.parent().unwrap_or(Path::new(""));
        let directory = if folder.as_os_str().is_empty() {
            std::env::current_dir()?
        } else {
            folder.canonicalize()?
        };
        let mut remaining = MAX_MESSAGE.saturating_sub(size);
        let mut count = 0;
        let load = machine.lua.create_function_mut(move |lua, name: String| {
            if name.len() > 200
                || name.split('.').any(|part| {
                    part.is_empty()
                        || !part
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                })
            {
                return Err(Error::runtime("expected a dotted Lua module name"));
            }
            count += 1;
            if count > 64 {
                return Err(Error::runtime("too many module imports"));
            }
            let file = name.replace('.', "/") + ".lua";
            let path = directory.join(&file).canonicalize()?;
            if !path.starts_with(&directory) || !path.is_file() {
                return Err(Error::runtime(
                    "module must be a file under the script directory",
                ));
            }
            let mut text = String::new();
            File::open(path)?
                .take(remaining as u64 + 1)
                .read_to_string(&mut text)?;
            remaining = remaining
                .checked_sub(text.len())
                .ok_or_else(|| Error::runtime("Lua sources exceed 1 MiB"))?;
            lua.load(&text)
                .set_mode(ChunkMode::Text)
                .set_name(format!("@{file}"))
                .into_function()
        })?;
        machine
            .lua
            .load(include_str!("require.lua"))
            .set_name("mpx/require.lua")
            .call::<()>(load)?;
        Ok(machine)
    }
}

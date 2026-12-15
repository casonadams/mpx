//! Lua is a small state machine, with one fresh VM per client script set.
//! Only Rust performs I/O. The CLI and the server service different requests
//! from suspended threads. The server never launches a local CLI helper.
mod bridge;
mod config;
mod dispatch;
mod event;
mod modules;
use super::{Error, MAX_MESSAGE, Result};
pub use config::{Scripts, default_path, load_config};
pub use event::message;
use mlua::{
    ChunkMode, HookTriggers, Lua, LuaOptions, StdLib, Table, Thread, ThreadStatus, VmState,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

impl From<mlua::Error> for Error {
    fn from(e: mlua::Error) -> Self {
        Self::bad(e.to_string().chars().take(1200).collect::<String>())
    }
}

pub struct Machine {
    lua: Lua,
    api: Table,
}

impl Machine {
    pub fn new(context: &Value, cli: bool) -> Result<Self> {
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.set_memory_limit(16 * 1024 * 1024)?;
        let api = bridge::install(&lua, context, cli)?;
        Ok(Self { lua, api })
    }

    pub fn start(&self, name: &str, source: &str) -> Result<Job> {
        if source.len() > MAX_MESSAGE {
            return Err(Error::bad("script too large"));
        }
        let f = self
            .lua
            .load(source)
            .set_mode(ChunkMode::Text)
            .set_name(format!("@{name}"))
            .into_function()?;
        Job::new(&self.lua, f, Value::Null)
    }

    pub fn callback(&self, which: &str, p: Value) -> Result<Job> {
        if !matches!(which, "action" | "key" | "event" | "layer" | "watching") {
            return Err(Error::bad("invalid script callback"));
        }
        Job::new(&self.lua, self.api.raw_get(which)?, p)
    }
}

#[derive(Debug)]
pub enum Step {
    Done(Value),
    Request(Value),
}

pub struct Job {
    lua: Lua,
    thread: Thread,
    fuel: Arc<AtomicUsize>,
    initial: Option<Value>,
    turns: usize,
}

impl Job {
    fn new(lua: &Lua, f: mlua::Function, p: Value) -> Result<Self> {
        let thread = lua.create_thread(f)?;
        let fuel = Arc::new(AtomicUsize::new(500));
        let remaining = Arc::clone(&fuel);
        // Yield at the instruction limit. Raising a normal Lua error would
        // let a script catch it with pcall and continue indefinitely.
        thread.set_hook(
            HookTriggers::new().every_nth_instruction(10000),
            move |_, _| {
                Ok(
                    if remaining
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                        .unwrap_or(0)
                        <= 1
                    {
                        VmState::Yield
                    } else {
                        VmState::Continue
                    },
                )
            },
        );
        Ok(Self {
            lua: lua.clone(),
            thread,
            fuel,
            initial: Some(p),
            turns: 0,
        })
    }

    pub fn advance(&mut self, result: Result<Value>) -> Result<Step> {
        self.turns += 1;
        if self.turns > 4096 {
            return Err(Error::bad("script call limit exceeded"));
        }
        let (value, err) = match result {
            Ok(v) => (self.initial.take().unwrap_or(v), None),
            Err(e) => (Value::Null, Some(e.message)),
        };
        let input = bridge::input(&self.lua, &value)?;
        let v = self.thread.resume::<mlua::Value>((input, err))?;
        if self.fuel.load(Ordering::Relaxed) == 0 {
            return Err(Error::bad("script instruction limit exceeded"));
        }
        let out = bridge::output(&self.lua, v)?;
        if self.thread.status() == ThreadStatus::Finished {
            Ok(Step::Done(out))
        } else if out["op"].is_string() {
            Ok(Step::Request(out))
        } else {
            Err(Error::bad("invalid script request"))
        }
    }

    /// Loading settings and inspecting definitions must not perform I/O.
    pub fn evaluate(mut self) -> Result<Value> {
        match self.advance(Ok(json!(null)))? {
            Step::Done(v) => Ok(v),
            Step::Request(_) => Err(Error::bad(
                "this operation is unavailable while loading scripts",
            )),
        }
    }
}

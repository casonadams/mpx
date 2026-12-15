use super::{Error, MAX_MESSAGE, Result};
use mlua::{Lua, LuaSerdeExt, SerializeOptions, Table, Value as L};
use serde_json::{Value, json};

pub(super) fn input(lua: &Lua, v: &Value) -> mlua::Result<L> {
    lua.to_value_with(
        v,
        SerializeOptions::new()
            .serialize_unit_to_null(false)
            .serialize_none_to_null(false),
    )
}

pub(super) fn install(lua: &Lua, context: &Value, cli: bool) -> Result<Table> {
    let location = lua.create_function(|lua, ()| {
        Ok(lua
            .inspect_stack(2)
            .map(|frame| {
                let source = frame.source();
                let name = source.short_src.as_deref().unwrap_or("init.lua");
                format!("{name}:{}", frame.curr_line())
            })
            .unwrap_or_else(|| "init.lua".to_string()))
    })?;
    let normalize = lua.create_function(|_, s: String| {
        let key = crate::rex::bindings::canonical(&s);
        let physical = key.contains('[') && key.ends_with(']');
        Ok((physical || crate::rex::input::key_event(&key, "press").is_ok()).then_some(key))
    })?;
    let array = lua.create_function(|lua, ()| lua.to_value(&json!([])))?;
    let json = lua.create_table()?;
    json.set(
        "decode",
        lua.create_function(|lua, s: mlua::String| {
            if s.as_bytes().len() > MAX_MESSAGE {
                return Err(mlua::Error::runtime("input too large"));
            }
            let value: Value =
                serde_json::from_slice(&s.as_bytes()).map_err(mlua::Error::external)?;
            input(lua, &value)
        })?,
    )?;
    json.set(
        "encode",
        lua.create_function(|lua, v: L| {
            Ok(output(lua, v).map_err(mlua::Error::external)?.to_string())
        })?,
    )?;
    let keys = lua
        .load(include_str!("keys.lua"))
        .set_name("mpx/keys.lua")
        .into_function()?;
    let settings = lua
        .load(include_str!("settings.lua"))
        .set_name("mpx/settings.lua")
        .into_function()?;
    let api = lua
        .load(include_str!("api.lua"))
        .set_name("mpx.lua")
        .call((
            input(lua, context)?,
            cli,
            location,
            normalize,
            array,
            json,
            keys,
            settings,
        ))?;
    // Only the trusted prelude needs to set metatables. In particular user
    // code cannot install a finalizer that runs outside the instruction hook.
    for k in ["setmetatable", "getmetatable"] {
        lua.globals().set(k, L::Nil)?
    }
    Ok(api)
}

/// Convert using raw table iteration, without invoking user metamethods.
/// Bound depth and expanded size as well as VM memory: an acyclic table
/// graph can expand exponentially when projected into a JSON tree.
pub(super) fn output(lua: &Lua, v: L) -> Result<Value> {
    let mut budget = MAX_MESSAGE;
    let v = convert(lua, v, &mut budget, 0)?;
    if v.to_string().len() > MAX_MESSAGE {
        return Err(Error::bad("script output too large"));
    }
    Ok(v)
}

fn charge(budget: &mut usize, cost: usize) -> Result<()> {
    *budget = budget
        .checked_sub(cost)
        .ok_or_else(|| Error::bad("script output too large"))?;
    Ok(())
}

fn convert(lua: &Lua, v: L, budget: &mut usize, depth: u32) -> Result<Value> {
    if depth >= 40 {
        return Err(Error::bad("script output is cyclic or too deep"));
    }
    charge(budget, 8)?;
    Ok(match v {
        L::Nil => Value::Null,
        L::Boolean(v) => Value::Bool(v),
        L::Integer(v) => json!(v),
        L::Number(v) if v.is_finite() => json!(v),
        L::String(s) => {
            charge(budget, s.as_bytes().len())?;
            Value::String(s.to_str()?.to_string())
        }
        L::Table(t) => {
            let mut object = serde_json::Map::new();
            let mut array = Vec::new();
            let len = t.raw_len();
            let is_list = len > 0 || t.metatable().is_some_and(|mt| mt == lua.array_metatable());
            for pair in t.pairs::<L, L>() {
                let (key, value) = pair?;
                let item = convert(lua, value, budget, depth + 1)?;
                match key {
                    L::String(k) if !is_list => {
                        charge(budget, k.as_bytes().len())?;
                        object.insert(k.to_str()?.to_string(), item);
                    }
                    L::Integer(n) if n > 0 && n as usize <= len => {
                        if len > MAX_MESSAGE / 8 {
                            return Err(Error::bad("script array too long"));
                        }
                        if array.is_empty() {
                            array.resize(len, Value::Null)
                        }
                        array[n as usize - 1] = item;
                    }
                    _ => return Err(Error::bad("expected a string-keyed object or a list")),
                }
            }
            if is_list {
                Value::Array(array)
            } else {
                Value::Object(object)
            }
        }
        _ => return Err(Error::bad("script returned a non-JSON value")),
    })
}

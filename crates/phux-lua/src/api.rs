//! The global `rex` table.
//!
//! Each function follows Rex's rules for where it works: in a configuration
//! file while it loads, later inside an action, key function or handler, or
//! in a script. See the table at the top of Rex's Lua reference.

mod actions;
mod calls;
mod keys;
mod misc;
mod script;
mod ui;

use std::rc::Rc;
use std::time::Duration;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};

use crate::host::Scope;
use crate::runtime::{Kind, State};

/// Builds `rex` and makes `io.popen` and `os.execute` raise errors.
pub(crate) fn install(lua: &Lua, state: &Rc<State>) -> mlua::Result<()> {
    let rex = lua.create_table()?;
    keys::install(lua, &rex, state)?;
    actions::install(lua, &rex, state)?;
    calls::install(lua, &rex, state)?;
    misc::install(lua, &rex, state)?;
    ui::install(lua, &rex, state)?;
    crate::exec::install(lua, &rex, state)?;
    if state.kind == Kind::Script {
        script::install(lua, &rex, state)?;
    }
    lua.globals().set("rex", rex)?;
    disable(lua, "io", "popen")?;
    disable(lua, "os", "execute")?;
    Ok(())
}

fn disable(lua: &Lua, lib: &str, name: &str) -> mlua::Result<()> {
    let Ok(table) = lua.globals().get::<Table>(lib) else {
        return Ok(());
    };
    let full = format!("{lib}.{name}");
    table.set(
        name,
        lua.create_function(move |_, _: MultiValue| -> mlua::Result<()> {
            Err(mlua::Error::runtime(format!(
                "{full} is not available in Rex: use rex.exec{{ \"git\", \"status\" }}, which takes an argv table and returns stdout, stderr and the exit code"
            )))
        })?,
    )
}

/// The `ctx` table an action, key function, timer, or handler receives.
pub(crate) fn ctx_table(lua: &Lua, scope: &Scope) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    ctx.set("session_id", scope.session_id.as_deref())?;
    ctx.set("block_id", scope.block_id.as_deref())?;
    ctx.set("client_id", scope.client_id.as_deref())?;
    ctx.set("origin", scope.origin.as_str())?;
    ctx.set("server", scope.server.as_deref())?;
    Ok(ctx)
}

/// Lua numbers can exceed Rust's duration range, including infinity.
pub(crate) fn seconds(value: f64) -> mlua::Result<Duration> {
    Duration::try_from_secs_f64(value)
        .map_err(|_| mlua::Error::runtime(format!("invalid duration: {value:?} seconds")))
}

/// A Lua number as text, without `.0` on whole numbers.
pub(crate) fn number_text(n: f64) -> String {
    #[allow(clippy::cast_possible_truncation)]
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    n.to_string()
}

/// `nil, message`: how a failed call returns.
pub(crate) fn fail(lua: &Lua, message: &str) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_vec(vec![
        LuaValue::Nil,
        LuaValue::String(lua.create_string(message)?),
    ]))
}

/// Whether the configuration file is still running from top to bottom.
pub(crate) const fn at_load(state: &State) -> bool {
    state.loading.get()
}

/// The arguments table, as JSON, from an optional Lua table.
pub(crate) fn args_json(
    value: &LuaValue,
) -> mlua::Result<serde_json::Map<String, serde_json::Value>> {
    match value {
        LuaValue::Nil => Ok(serde_json::Map::new()),
        LuaValue::Table(_) => match crate::json::to_json(value).map_err(mlua::Error::external)? {
            serde_json::Value::Object(map) => Ok(map),
            serde_json::Value::Array(items) if items.is_empty() => Ok(serde_json::Map::new()),
            _ => Err(mlua::Error::runtime("arguments must be a table with names")),
        },
        other => Err(mlua::Error::runtime(format!(
            "arguments must be a table, got {}",
            other.type_name()
        ))),
    }
}

#[cfg(test)]
mod tests;

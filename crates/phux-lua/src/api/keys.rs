//! `rex.bind`, `rex.unbind`, `rex.mode`, `rex.bindings`, `rex.modes`.

use std::rc::Rc;

use mlua::{Function, Lua, Table, Value as LuaValue};

use super::at_load;
use crate::host::Level;
use crate::keys::KeySpec;
use crate::runtime::{Binding, Diagnostic, Kind, Mode, State, Target, caller};

pub(super) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    let st = Rc::clone(state);
    rex.set(
        "bind",
        lua.create_function(
            move |lua, (key, target, args): (String, LuaValue, LuaValue)| {
                bind(lua, &st, &key, target, &args)
            },
        )?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "unbind",
        lua.create_function(move |lua, (key, target): (LuaValue, LuaValue)| {
            unbind(lua, &st, &key, &target)
        })?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "mode",
        lua.create_function(move |lua, (name, options): (LuaValue, Option<Table>)| {
            mode(lua, &st, &name, options.as_ref())
        })?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "bindings",
        lua.create_function(move |lua, filter: Option<Table>| bindings(lua, &st, filter.as_ref()))?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "modes",
        lua.create_function(move |lua, ()| modes(lua, &st))?,
    )?;
    Ok(())
}

fn error(state: &State, source: Option<String>, message: String) {
    state.host.log(Level::Error, &message);
    state.diagnostics.borrow_mut().push(Diagnostic {
        level: Level::Error,
        source,
        message,
    });
}

fn bind(
    lua: &Lua,
    state: &State,
    key: &str,
    target: LuaValue,
    args: &LuaValue,
) -> mlua::Result<()> {
    if state.kind == Kind::Script {
        return Ok(());
    }
    let is_fn = matches!(target, LuaValue::Function(_));
    if !at_load(state) && !is_fn {
        return Err(mlua::Error::runtime(
            "rex.bind: a binding to an action is read when the file loads and cannot be added while it runs",
        ));
    }
    let source = caller(lua);
    let spec = match KeySpec::parse(key) {
        Ok(spec) => spec,
        Err(e) => {
            error(state, source, e.to_string());
            return Ok(());
        }
    };
    let target = match target {
        LuaValue::String(name) => {
            let name = name.to_string_lossy();
            let args = match args {
                LuaValue::Nil => None,
                other => Some(crate::json::to_json(other).map_err(mlua::Error::external)?),
            };
            if let Err(e) = check_action(state, &name, args.as_ref()) {
                error(state, source, format!("rex.bind {key:?}: {e}"));
                return Ok(());
            }
            Target::Action { name, args }
        }
        LuaValue::Function(f) => {
            if spec.mode.is_some() {
                return Err(mlua::Error::runtime(format!(
                    "rex.bind: {key:?} binds a function, but a binding in a mode can only bind an action by name, so define one with rex.action and bind that"
                )));
            }
            Target::Function(lua.create_registry_value(f)?)
        }
        other => {
            return Err(mlua::Error::runtime(format!(
                "rex.bind: expected an action name or a function, got {}",
                other.type_name()
            )));
        }
    };
    let id = state.next_id();
    state.bindings.borrow_mut().push(Binding {
        key: spec,
        target,
        source,
        id,
    });
    Ok(())
}

/// Whether the Lua's capabilities let a key run the client action `name`.
fn check_action(
    state: &State,
    name: &str,
    args: Option<&serde_json::Value>,
) -> Result<(), crate::caps::Denied> {
    match args {
        Some(serde_json::Value::Object(map)) => state.caps.check_call(name, map),
        _ => state.caps.check_call(name, &crate::host::Args::new()),
    }
}

fn same_target(lua: &Lua, binding: &Binding, target: &LuaValue) -> bool {
    match (target, &binding.target) {
        (LuaValue::Nil, _) => true,
        (LuaValue::String(name), Target::Action { name: bound, .. }) => {
            name.to_string_lossy() == *bound
        }
        (LuaValue::Function(f), Target::Function(key)) => lua
            .registry_value::<Function>(key)
            .is_ok_and(|bound| bound.to_pointer() == f.to_pointer()),
        _ => false,
    }
}

fn unbind(lua: &Lua, state: &State, key: &LuaValue, target: &LuaValue) -> mlua::Result<i64> {
    if state.kind == Kind::Script {
        return Ok(0);
    }
    match key {
        LuaValue::String(key) => unbind_key(lua, state, &key.to_string_lossy(), target),
        LuaValue::Table(t) => {
            if !at_load(state) {
                return Err(mlua::Error::runtime(
                    "rex.unbind: a mode or a binding from rex.bindings is removed while the file loads and cannot be removed while it runs",
                ));
            }
            if let Some(mode) = t
                .get::<Option<String>>("mode")?
                .filter(|_| t.get::<LuaValue>("_id").is_ok_and(|v| v.is_nil()))
            {
                return Ok(remove_mode(state, &mode));
            }
            let id: Option<u64> = t.get("_id")?;
            let mut bindings = state.bindings.borrow_mut();
            let before = bindings.len();
            bindings.retain(|b| Some(b.id) != id);
            if bindings.len() == before {
                return Err(mlua::Error::runtime(
                    "rex.unbind: this binding from rex.bindings was already removed",
                ));
            }
            Ok(1)
        }
        other => Err(mlua::Error::runtime(format!(
            "rex.unbind: expected a key, a binding or {{ mode = name }}, got {}",
            other.type_name()
        ))),
    }
}

fn unbind_key(lua: &Lua, state: &State, key: &str, target: &LuaValue) -> mlua::Result<i64> {
    if !at_load(state) && !matches!(target, LuaValue::Function(_)) {
        return Err(mlua::Error::runtime(
            "rex.unbind: a binding to an action is removed while the file loads and cannot be removed while it runs",
        ));
    }
    let spec = match KeySpec::parse(key) {
        Ok(spec) => spec,
        Err(e) => {
            error(state, caller(lua), e.to_string());
            return Ok(0);
        }
    };
    let mut bindings = state.bindings.borrow_mut();
    let before = bindings.len();
    bindings.retain(|b| !(b.key == spec && same_target(lua, b, target)));
    let removed = before - bindings.len();
    drop(bindings);
    if !matches!(target, LuaValue::Function(_)) {
        state.unbound.borrow_mut().push(spec);
    }
    Ok(i64::try_from(removed).unwrap_or(i64::MAX))
}

fn remove_mode(state: &State, mode: &str) -> i64 {
    state.modes.borrow_mut().retain(|m| m.name != mode);
    state
        .unbound
        .borrow_mut()
        .retain(|k| k.mode.as_deref() != Some(mode));
    let mut bindings = state.bindings.borrow_mut();
    let before = bindings.len();
    bindings.retain(|b| b.key.mode.as_deref() != Some(mode));
    i64::try_from(before - bindings.len()).unwrap_or(i64::MAX)
}

fn mode(lua: &Lua, state: &State, name: &LuaValue, options: Option<&Table>) -> mlua::Result<()> {
    if state.kind == Kind::Script {
        return Ok(());
    }
    if !at_load(state) {
        return Err(mlua::Error::runtime(
            "rex.mode: a mode is declared when the file loads and cannot be declared while it runs",
        ));
    }
    let LuaValue::String(name) = name else {
        return Err(mlua::Error::runtime(format!(
            "rex.mode: expected a string, got {}",
            name.type_name()
        )));
    };
    let name = name.to_string_lossy();
    let exclusive = match options {
        Some(options) => match options.get::<LuaValue>("exclusive")? {
            LuaValue::Nil => false,
            LuaValue::Boolean(b) => b,
            other => {
                return Err(mlua::Error::runtime(format!(
                    "rex.mode: option \"exclusive\" must be a boolean, got {}",
                    other.type_name()
                )));
            }
        },
        None => false,
    };
    let source = caller(lua);
    let mut modes = state.modes.borrow_mut();
    if let Some(existing) = modes.iter_mut().find(|m| m.name == name) {
        existing.exclusive = exclusive;
        existing.source = source;
    } else {
        modes.push(Mode {
            name,
            exclusive,
            source,
        });
    }
    Ok(())
}

fn later_error(state: &State, what: &str) -> mlua::Result<()> {
    if at_load(state) {
        return Ok(());
    }
    Err(mlua::Error::runtime(format!(
        "rex.{what}: {what} are listed while the file loads and cannot be listed while it runs"
    )))
}

fn bindings(lua: &Lua, state: &State, filter: Option<&Table>) -> mlua::Result<Table> {
    later_error(state, "bindings")?;
    let get = |field: &str| -> mlua::Result<Option<String>> {
        filter.map_or(Ok(None), |f| f.get::<Option<String>>(field))
    };
    let (key, mode, action) = (get("key")?, get("mode")?, get("action")?);
    let key = match key.as_deref().map(filter_key).transpose() {
        Ok(key) => key,
        Err(message) => {
            error(state, caller(lua), format!("rex.bindings: {message}"));
            return lua.create_table();
        }
    };
    let bindings = state.bindings.borrow();
    let matches = bindings.iter().filter(|binding| {
        matches_filter(binding, key.as_ref(), mode.as_deref(), action.as_deref())
    });
    let out = lua.create_table()?;
    for binding in matches {
        out.raw_push(binding_row(lua, binding)?)?;
    }
    Ok(out)
}

fn matches_filter(
    binding: &Binding,
    key: Option<&KeySpec>,
    mode: Option<&str>,
    action: Option<&str>,
) -> bool {
    let name = match &binding.target {
        Target::Action { name, .. } => Some(name.as_str()),
        Target::Function(_) => None,
    };
    key.is_none_or(|k| k.chords == binding.key.chords)
        && mode.is_none_or(|m| Some(m) == binding.key.mode.as_deref())
        && action.is_none_or(|a| Some(a) == name)
}

fn filter_key(text: &str) -> Result<KeySpec, String> {
    let key = KeySpec::parse(text).map_err(|e| e.to_string())?;
    if let Some(mode) = &key.mode {
        return Err(format!(
            "put mode {mode:?} in the `mode` field, not in `key`"
        ));
    }
    Ok(key)
}

fn binding_row(lua: &Lua, binding: &Binding) -> mlua::Result<Table> {
    let row = lua.create_table()?;
    row.set("key", binding.key.key())?;
    row.set("mode", binding.key.mode.as_deref())?;
    set_target(lua, &row, &binding.target)?;
    row.set("source", binding.source.as_deref())?;
    row.set("_id", binding.id)?;
    Ok(row)
}

fn set_target(lua: &Lua, row: &Table, target: &Target) -> mlua::Result<()> {
    match target {
        Target::Action { name, args } => {
            row.set("action", name.as_str())?;
            if let Some(args) = args {
                row.set("args", crate::json::to_lua(lua, args)?)?;
            }
        }
        Target::Function(f) => row.set("fn", lua.registry_value::<Function>(f)?)?,
    }
    Ok(())
}

fn modes(lua: &Lua, state: &State) -> mlua::Result<Table> {
    later_error(state, "modes")?;
    let out = lua.create_table()?;
    for mode in state.all_modes() {
        let row = lua.create_table()?;
        row.set("name", mode.name)?;
        row.set("exclusive", mode.exclusive)?;
        row.set("source", mode.source)?;
        out.raw_push(row)?;
    }
    Ok(out)
}

//! `rex.action`, `rex.invoke`, and `rex.client.queue`.

use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, Value as LuaValue};

use super::{args_json, at_load, fail};
use crate::runtime::{Action, Kind, RunError, State, caller, run_action};

pub(super) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    let st = Rc::clone(state);
    rex.set(
        "action",
        lua.create_function(move |lua, spec: LuaValue| define(lua, &st, spec))?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "invoke",
        lua.create_function(move |lua, (name, args): (String, LuaValue)| {
            invoke(lua, &st, &name, &args)
        })?,
    )?;
    let client = lua.create_table()?;
    let st = Rc::clone(state);
    client.set(
        "queue",
        lua.create_function(move |_, (name, args): (LuaValue, LuaValue)| queue(&st, &name, &args))?,
    )?;
    rex.set("client", client)?;
    Ok(())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn define(lua: &Lua, state: &State, spec: LuaValue) -> mlua::Result<()> {
    if !at_load(state) {
        return Err(mlua::Error::runtime(
            "rex.action: an action is defined when the file loads and cannot be added while it runs",
        ));
    }
    let LuaValue::Table(spec) = spec else {
        return Err(mlua::Error::runtime(format!(
            "rex.action: expected a table, got {}",
            spec.type_name()
        )));
    };
    let name: String = spec
        .get::<Option<String>>("name")?
        .ok_or_else(|| mlua::Error::runtime("rex.action: name is required"))?;
    if !valid_name(&name) {
        return Err(mlua::Error::runtime(format!(
            "action name {name:?} must match [a-z0-9_]+"
        )));
    }
    let title: String = spec
        .get::<Option<String>>("title")?
        .ok_or_else(|| mlua::Error::runtime(format!("rex.action {name:?}: title is required")))?;
    let run: Function = spec.get::<Option<Function>>("run")?.ok_or_else(|| {
        mlua::Error::runtime(format!("rex.action {name:?}: run must be a function"))
    })?;
    let args = match spec.get::<LuaValue>("args")? {
        LuaValue::Nil => None,
        declared => {
            let declared = crate::json::to_json(&declared).map_err(mlua::Error::external)?;
            Some(
                crate::args::schema(&declared)
                    .map_err(|e| mlua::Error::runtime(format!("rex.action {name:?}: {e}")))?,
            )
        }
    };
    let source = caller(lua);
    if state.actions.borrow().iter().any(|a| a.name == name) {
        state.warn(
            source.clone(),
            format!("action {name:?} is defined twice; the later definition wins"),
        );
        state.actions.borrow_mut().retain(|a| a.name != name);
    }
    let action = Action {
        name,
        title,
        description: spec.get("description")?,
        category: spec
            .get::<Option<String>>("category")?
            .unwrap_or_else(|| "Actions".to_owned()),
        keywords: spec.get("keywords")?,
        args,
        repeats: spec.get::<Option<bool>>("repeats")?.unwrap_or(false),
        source,
        run: lua.create_registry_value(run)?,
    };
    state.actions.borrow_mut().push(action);
    Ok(())
}

fn invoke(lua: &Lua, state: &State, name: &str, args: &LuaValue) -> mlua::Result<MultiValue> {
    if at_load(state) && state.kind == Kind::Config {
        state.warn(
            caller(lua),
            "rex.invoke: an action invoked while the file loads has no session or client",
        );
    }
    let args = args_json(args)?;
    let scope = state.scope();
    let own = state.actions.borrow().iter().any(|a| a.name == name);
    let result = if own {
        run_action(lua, state, name, args, &scope)
    } else if state.kind == Kind::Script {
        state
            .caps
            .check_call(name, &args)
            .map_err(|e| RunError::Lua(e.to_string()))
            .and_then(|()| {
                state
                    .host
                    .invoke(name, args, &scope)
                    .map_err(|e| RunError::Lua(e.to_string()))
            })
    } else {
        Err(RunError::UnknownAction(name.to_owned()))
    };
    match result {
        Ok(value) => Ok(MultiValue::from_vec(vec![crate::json::to_lua(
            lua, &value,
        )?])),
        Err(e) => fail(lua, &e.to_string()),
    }
}

fn queue(state: &State, name: &LuaValue, args: &LuaValue) -> mlua::Result<()> {
    let LuaValue::String(name) = name else {
        return Err(mlua::Error::runtime(
            "rex.client.queue: action name is required",
        ));
    };
    let name = name.to_string_lossy();
    let args = args_json(args)
        .map_err(|e| mlua::Error::runtime(format!("rex.client.queue: args: {e}")))?;
    state
        .caps
        .check_call(&name, &args)
        .map_err(|e| mlua::Error::runtime(format!("rex.client.queue: {e}")))?;
    if state.kind == Kind::Script {
        let scope = state.scope();
        return state
            .host
            .perform(&name, args, &scope)
            .map(|_| ())
            .map_err(|e| {
                mlua::Error::runtime(format!("rex.client.queue: performing {name:?}: {e}"))
            });
    }
    let mut frames = state.frames.borrow_mut();
    let queued = frames
        .iter_mut()
        .rev()
        .find(|f| f.in_action)
        .and_then(|f| f.queue.as_mut());
    match queued {
        Some(queue) if !at_load(state) => {
            queue.push((name, args));
            Ok(())
        }
        _ => Err(mlua::Error::runtime(format!(
            "rex.client.queue: no client to perform {name:?}: nothing is being invoked"
        ))),
    }
}

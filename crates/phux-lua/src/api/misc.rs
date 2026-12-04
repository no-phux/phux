//! `rex.set`, `rex.host`, `rex.match`, `rex.json`, `rex.log`, and the
//! configuration file's `rex.on`, which only warns.

use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, Value as LuaValue};
use serde_json::Value;

use super::{at_load, fail};
use crate::host::Level;
use crate::runtime::{Diagnostic, Kind, State, caller};

pub(super) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    let st = Rc::clone(state);
    rex.set(
        "set",
        lua.create_function(move |lua, (key, value): (LuaValue, LuaValue)| {
            set(lua, &st, &key, &value)
        })?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "host",
        lua.create_function(move |lua, spec: LuaValue| host(lua, &st, &spec))?,
    )?;
    install_match(lua, rex)?;
    install_json(lua, rex)?;
    let st = Rc::clone(state);
    rex.set(
        "log",
        lua.create_function(move |_, (a, b): (LuaValue, LuaValue)| log(&st, &a, &b))?,
    )?;
    if state.kind == Kind::Config {
        let st = Rc::clone(state);
        rex.set(
            "on",
            lua.create_function(move |lua, (_event, _func): (String, Function)| {
                if !at_load(&st) {
                    return Err(mlua::Error::runtime("rex.on: handlers are registered while the script loads"));
                }
                st.warn(
                    caller(lua),
                    "rex.on here hears nothing. Handlers run from scripts started with `phux lua do`",
                );
                Ok(())
            })?,
        )?;
    }
    Ok(())
}

fn config_only(state: &State, what: &str, later: &str) -> mlua::Result<bool> {
    if state.kind == Kind::Script {
        return Ok(false);
    }
    if !at_load(state) {
        return Err(mlua::Error::runtime(format!("rex.{what}: {later}")));
    }
    Ok(true)
}

fn setting_value(value: &LuaValue) -> Result<Value, String> {
    match value {
        LuaValue::Boolean(_)
        | LuaValue::String(_)
        | LuaValue::Integer(_)
        | LuaValue::Number(_)
        | LuaValue::Table(_) => {
            let json = crate::json::to_json(value).map_err(|e| e.to_string())?;
            if contains_null(&json) {
                return Err(
                    "a value may only hold tables, strings, numbers and booleans".to_owned(),
                );
            }
            Ok(json)
        }
        other => Err(format!(
            "a value may only hold tables, strings, numbers and booleans ({})",
            other.type_name()
        )),
    }
}

fn contains_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.iter().any(contains_null),
        Value::Object(map) => map.values().any(contains_null),
        _ => false,
    }
}

fn set(lua: &Lua, state: &State, key: &LuaValue, value: &LuaValue) -> mlua::Result<()> {
    if !config_only(
        state,
        "set",
        "settings can only be set while the file loads",
    )? {
        return Ok(());
    }
    let LuaValue::String(key) = key else {
        return Err(mlua::Error::runtime(format!(
            "rex.set: expected the setting's name as a string, got {}",
            key.type_name()
        )));
    };
    let key = key.to_string_lossy();
    let source = caller(lua);
    if value.is_nil() {
        report(
            state,
            source,
            format!(
                "rex.set({key:?}): expected a value, got nil. Set an item to false to remove it"
            ),
        );
        return Ok(());
    }
    match setting_value(value) {
        Ok(Value::Bool(false)) => {
            state.settings.borrow_mut().remove(&key);
        }
        Ok(json) => {
            state.settings.borrow_mut().insert(key, json);
        }
        Err(e) => report(state, source, format!("rex.set({key:?}): {e}")),
    }
    Ok(())
}

fn report(state: &State, source: Option<String>, message: String) {
    state.host.log(Level::Error, &message);
    state.diagnostics.borrow_mut().push(Diagnostic {
        level: Level::Error,
        source,
        message,
    });
}

fn host(lua: &Lua, state: &State, spec: &LuaValue) -> mlua::Result<()> {
    if !config_only(
        state,
        "host",
        "hosts can only be declared while the file loads",
    )? {
        return Ok(());
    }
    let source = caller(lua);
    let LuaValue::Table(_) = spec else {
        report(
            state,
            source,
            format!(
                "rex.host: expected a table, got {}, so no host was declared",
                spec.type_name()
            ),
        );
        return Ok(());
    };
    let Ok(Value::Object(mut map)) = crate::json::to_json(spec) else {
        report(
            state,
            source,
            "rex.host: expected a table of fields".to_owned(),
        );
        return Ok(());
    };
    if !map.get("label").is_some_and(Value::is_string) {
        report(
            state,
            source,
            "rex.host: member \"label\" is required".to_owned(),
        );
        return Ok(());
    }
    match (map.remove("endpoint"), map.contains_key("endpoints")) {
        (Some(_), true) => {
            report(
                state,
                source,
                "rex.host: set \"endpoint\" or \"endpoints\", not both".to_owned(),
            );
            return Ok(());
        }
        (Some(one), false) => {
            map.insert("endpoints".to_owned(), Value::Array(vec![one]));
        }
        (None, true) => {}
        (None, false) => {
            report(
                state,
                source,
                "rex.host: member \"endpoints\" is required".to_owned(),
            );
            return Ok(());
        }
    }
    if let Some(source) = source {
        map.insert("source".to_owned(), Value::String(source));
    }
    state.hosts.borrow_mut().push(Value::Object(map));
    Ok(())
}

/// A matcher table: `{ matcher = name, prefix = ... }`, callable with
/// options to make a new one.
fn matcher(lua: &Lua, name: &'static str, options: Option<&Table>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("matcher", name)?;
    if let Some(options) = options {
        for pair in options.pairs::<String, LuaValue>() {
            let (key, value) = pair?;
            if key != "prefix" {
                return Err(mlua::Error::runtime(format!(
                    "rex.match.{name}: unknown option {key:?}"
                )));
            }
            if !matches!(value, LuaValue::String(_)) {
                return Err(mlua::Error::runtime(format!(
                    "rex.match.{name}: prefix must be a string"
                )));
            }
            t.set(key, value)?;
        }
    }
    let meta = lua.create_table()?;
    meta.set(
        "__call",
        lua.create_function(move |lua, (_, options): (LuaValue, Option<Table>)| {
            matcher(lua, name, options.as_ref())
        })?,
    )?;
    t.set_metatable(Some(meta))?;
    Ok(t)
}

fn install_match(lua: &Lua, rex: &Table) -> mlua::Result<()> {
    let m = lua.create_table()?;
    for name in ["uuid", "id", "name", "any"] {
        m.set(name, matcher(lua, name, None)?)?;
    }
    m.set(
        "under",
        lua.create_function(|lua, dir: LuaValue| {
            let LuaValue::String(dir) = dir else {
                return Err(mlua::Error::runtime(format!(
                    "rex.match.under: expected a directory as a string, got {}",
                    dir.type_name()
                )));
            };
            let dir = dir.to_string_lossy();
            if !(dir.starts_with('/') || dir.starts_with('~')) {
                return Err(mlua::Error::runtime("rex.match.under needs a directory"));
            }
            let t = lua.create_table()?;
            t.set("matcher", "under")?;
            t.set("dir", dir)?;
            Ok(t)
        })?,
    )?;
    rex.set("match", m)
}

fn install_json(lua: &Lua, rex: &Table) -> mlua::Result<()> {
    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|lua, (value, opts): (LuaValue, Option<Table>)| {
            let indent = opts
                .map(|o| o.get::<Option<bool>>("indent"))
                .transpose()?
                .flatten()
                .unwrap_or(false);
            match crate::json::to_json(&value) {
                Ok(v) => Ok(MultiValue::from_vec(vec![LuaValue::String(
                    lua.create_string(crate::json::text(&v, indent))?,
                )])),
                Err(e) => fail(lua, &e.to_string()),
            }
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(|lua, text: mlua::LuaString| {
            match serde_json::from_slice::<Value>(&text.as_bytes()) {
                Ok(v) => Ok(MultiValue::from_vec(vec![crate::json::to_lua(lua, &v)?])),
                Err(e) => fail(lua, &e.to_string()),
            }
        })?,
    )?;
    rex.set("json", json)
}

fn text(value: &LuaValue) -> String {
    match value {
        LuaValue::String(s) => s.to_string_lossy(),
        LuaValue::Integer(n) => n.to_string(),
        LuaValue::Number(n) => super::number_text(*n),
        LuaValue::Nil => "nil".to_owned(),
        LuaValue::Boolean(b) => b.to_string(),
        other => crate::json::to_json(other)
            .map_or_else(|_| other.type_name().to_owned(), |v| v.to_string()),
    }
}

fn log(state: &State, a: &LuaValue, b: &LuaValue) -> mlua::Result<()> {
    let (level, message) = if b.is_nil() {
        (Level::Info, text(a))
    } else {
        let word = text(a);
        let level = Level::parse(&word).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "rex.log: level must be debug, info, warn or error, got {word:?}"
            ))
        })?;
        (level, text(b))
    };
    state.host.log(level, &message);
    Ok(())
}

//! `rex.session.<method>`, `rex.call`, `rex.block.call`, `rex.layout`,
//! `rex.servers`, and `rex.server`.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use serde_json::Value;

use super::{args_json, at_load, fail};
use crate::host::{Args, Host, Listen};
use crate::runtime::{Kind, State, caller};

/// How a call fills in IDs that were left out.
#[derive(Clone, Copy)]
enum Fill {
    /// `rex.session.*` and `rex.call`: the session.
    Session,
    /// `rex.block.call`: the session and the block.
    Block,
    /// Calls through `rex.server(label)`: nothing.
    Nothing,
}

pub(super) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    let host = Rc::clone(&state.host);
    install_calls(lua, rex, state, &host, true)?;
    install_layout(lua, rex)?;
    let st = Rc::clone(state);
    rex.set(
        "servers",
        lua.create_function(move |_, ()| Ok(st.host.servers()))?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "server",
        lua.create_function(move |lua, label: String| {
            st.caps
                .check_network(&format!("rex.server({label:?})"))
                .map_err(|e| mlua::Error::runtime(e.to_string()))?;
            let host = st.host.server(&label).ok_or_else(|| {
                mlua::Error::runtime(format!("rex.server: unknown server {label:?}"))
            })?;
            let api = lua.create_table()?;
            install_calls(lua, &api, &st, &host, false)?;
            Ok(api)
        })?,
    )?;
    Ok(())
}

/// Installs `session`, `call`, and `block` on `api`, sending to `host`.
fn install_calls(
    lua: &Lua,
    api: &Table,
    state: &Rc<State>,
    host: &Rc<dyn Host>,
    local: bool,
) -> mlua::Result<()> {
    let (session_fill, block_fill) = if local {
        (Fill::Session, Fill::Block)
    } else {
        (Fill::Nothing, Fill::Nothing)
    };
    let session = lua.create_table()?;
    let meta = lua.create_table()?;
    let (st, h) = (Rc::clone(state), Rc::clone(host));
    meta.set(
        "__index",
        lua.create_function(move |lua, (_, method): (LuaValue, String)| {
            let (st, h) = (Rc::clone(&st), Rc::clone(&h));
            let full = format!("session.{method}");
            lua.create_function(move |lua, args: LuaValue| {
                call(lua, &st, &*h, &full, &args, session_fill)
            })
        })?,
    )?;
    session.set_metatable(Some(meta))?;
    api.set("session", session)?;
    let (st, h) = (Rc::clone(state), Rc::clone(host));
    api.set(
        "call",
        lua.create_function(move |lua, (method, args): (String, LuaValue)| {
            call(lua, &st, &*h, &method, &args, session_fill)
        })?,
    )?;
    let block = lua.create_table()?;
    let (st, h) = (Rc::clone(state), Rc::clone(host));
    block.set(
        "call",
        lua.create_function(
            move |lua, (creator, method, args): (String, String, LuaValue)| {
                call(
                    lua,
                    &st,
                    &*h,
                    &format!("{creator}.{method}"),
                    &args,
                    block_fill,
                )
            },
        )?,
    )?;
    api.set("block", block)?;
    Ok(())
}

fn fill(state: &State, args: &mut Args, how: Fill) {
    let scope = state.scope();
    let mut set = |key: &str, value: Option<String>| {
        if let Some(value) = value
            && !args.contains_key(key)
        {
            args.insert(key.to_owned(), Value::String(value));
        }
    };
    match how {
        Fill::Session => set("session_id", scope.session_id),
        Fill::Block => {
            set("session_id", scope.session_id);
            set("block_id", scope.block_id);
        }
        Fill::Nothing => {}
    }
}

fn call(
    lua: &Lua,
    state: &State,
    host: &dyn Host,
    method: &str,
    args: &LuaValue,
    how: Fill,
) -> mlua::Result<MultiValue> {
    if at_load(state) && state.kind == Kind::Config {
        let message =
            format!("{method}: the configuration file can't call the server while it loads");
        state.warn(caller(lua), message.clone());
        return fail(lua, &message);
    }
    let mut args = args_json(args)?;
    let takes_session = !matches!(how, Fill::Session)
        || method.starts_with("session.")
        || method.starts_with("block.");
    if takes_session {
        fill(state, &mut args, how);
    }
    if let Err(e) = state.caps.check_call(method, &args) {
        return fail(lua, &e.to_string());
    }
    let result = host.call(method, args.clone());
    if result.is_ok() && state.kind == Kind::Script {
        follow(state, method, &args);
    }
    match result {
        Ok(Value::Null) => Ok(MultiValue::from_vec(vec![LuaValue::Table(
            lua.create_table()?,
        )])),
        Ok(value) => Ok(MultiValue::from_vec(vec![crate::json::to_lua(
            lua, &value,
        )?])),
        Err(e) => fail(lua, &e.to_string()),
    }
}

/// `session.attach` and `session.detach` change which sessions a script
/// hears.
fn follow(state: &State, method: &str, args: &Args) {
    let Some(session) = args.get("session_id").and_then(Value::as_str) else {
        return;
    };
    {
        let mut listen = state.listen.borrow_mut();
        let Listen::Sessions(sessions) = &mut *listen else {
            return;
        };
        match method {
            "session.attach" if !sessions.iter().any(|s| s == session) => {
                sessions.push(session.to_owned());
            }
            "session.detach" => sessions.retain(|s| s != session),
            _ => return,
        }
    }
    if state.listening.get() {
        let listen = state.listen.borrow().clone();
        let _ = state.host.listen(&listen, state.sink());
    }
}

fn install_layout(lua: &Lua, rex: &Table) -> mlua::Result<()> {
    let layout = lua.create_table()?;
    layout.set(
        "block",
        lua.create_function(|lua, spec: Table| {
            let node = lua.create_table()?;
            node.set("block", spec)?;
            Ok(node)
        })?,
    )?;
    for direction in ["horizontal", "vertical"] {
        layout.set(
            direction,
            lua.create_function(move |lua, (ratio, before, after): (f64, Table, Table)| {
                if !(0.0..=1.0).contains(&ratio) {
                    return Err(mlua::Error::runtime(format!(
                        "rex.layout.{direction}: ratio must be between 0 and 1, got {ratio}"
                    )));
                }
                let split = lua.create_table()?;
                split.set("direction", direction)?;
                split.set("ratio", ratio)?;
                split.set("before", before)?;
                split.set("after", after)?;
                let node = lua.create_table()?;
                node.set("split", split)?;
                Ok(node)
            })?,
        )?;
    }
    rex.set("layout", layout)
}

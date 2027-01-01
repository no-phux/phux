//! The standard library, held to [`Capabilities`].
//!
//! With [`Capabilities::ALL`] nothing here is installed and Lua has Rex's
//! standard library. Otherwise the functions that reach files check the
//! path first, native code and precompiled chunks are refused, `os.exit`
//! is refused (it would end the host), and `debug` keeps only `getinfo`
//! and `traceback`, which plugins use to find their own files.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, MultiValue, Table, Value as LuaValue};

use crate::caps::{Capabilities, Denied};

/// Holds `lua`'s standard library to `caps`.
pub(crate) fn install(lua: &Lua, caps: &Rc<Capabilities>) -> mlua::Result<()> {
    if caps.is_all() {
        return Ok(());
    }
    let globals = lua.globals();
    install_io(lua, &globals.get("io")?, caps)?;
    install_os(lua, &globals.get("os")?, caps)?;
    install_loaders(lua, &globals, caps)?;
    install_package(lua, &globals.get("package")?, caps)?;
    trim_debug(lua, &globals.get("debug")?)?;
    Ok(())
}

fn denied(denied: &Denied) -> mlua::Error {
    mlua::Error::runtime(denied.to_string())
}

/// `nil, message`, as `io.open` fails.
fn fail(lua: &Lua, denied: &Denied) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_vec(vec![
        LuaValue::Nil,
        LuaValue::String(lua.create_string(denied.to_string())?),
    ]))
}

/// Replaces `table[name]` with `wrap(lua, original, args)`.
fn wrap<F>(lua: &Lua, table: &Table, name: &str, wrap: F) -> mlua::Result<()>
where
    F: Fn(&Lua, &Function, MultiValue) -> mlua::Result<MultiValue> + 'static,
{
    let Ok(original) = table.get::<Function>(name) else {
        return Ok(());
    };
    table.set(
        name,
        lua.create_function(move |lua, args: MultiValue| wrap(lua, &original, args))?,
    )
}

/// The path argument at `index`, byte for byte, when it is a string or a
/// number, which Lua takes as one.
fn path_arg(lua: &Lua, args: &MultiValue, index: usize) -> Option<PathBuf> {
    let value = args.get(index)?;
    if !matches!(
        value,
        LuaValue::String(_) | LuaValue::Integer(_) | LuaValue::Number(_)
    ) {
        return None;
    }
    let text = lua.coerce_string(value.clone()).ok()??;
    Some(PathBuf::from(OsStr::from_bytes(&text.as_bytes())))
}

fn install_io(lua: &Lua, io: &Table, caps: &Rc<Capabilities>) -> mlua::Result<()> {
    let c = Rc::clone(caps);
    wrap(lua, io, "open", move |lua, open, args| {
        let Some(path) = path_arg(lua, &args, 0) else {
            return open.call(args);
        };
        let mode = match args.get(1) {
            Some(LuaValue::String(m)) => m.to_string_lossy(),
            _ => "r".to_owned(),
        };
        let reads = mode.contains('r') || mode.contains('+');
        let writes = mode.contains('w') || mode.contains('a') || mode.contains('+');
        if reads && let Err(e) = c.check_read(&path) {
            return fail(lua, &e);
        }
        if writes && let Err(e) = c.check_write(&path) {
            return fail(lua, &e);
        }
        open.call(args)
    })?;
    for (name, write) in [("lines", false), ("input", false), ("output", true)] {
        let c = Rc::clone(caps);
        wrap(lua, io, name, move |lua, original, args| {
            if let Some(path) = path_arg(lua, &args, 0) {
                let checked = if write {
                    c.check_write(&path)
                } else {
                    c.check_read(&path)
                };
                checked.map_err(|e| denied(&e))?;
            }
            original.call(args)
        })?;
    }
    Ok(())
}

fn install_os(lua: &Lua, os: &Table, caps: &Rc<Capabilities>) -> mlua::Result<()> {
    let c = Rc::clone(caps);
    wrap(lua, os, "remove", move |lua, remove, args| {
        if let Some(path) = path_arg(lua, &args, 0)
            && let Err(e) = c.check_write(&path)
        {
            return fail(lua, &e);
        }
        remove.call(args)
    })?;
    let c = Rc::clone(caps);
    wrap(lua, os, "rename", move |lua, rename, args| {
        for index in [0, 1] {
            if let Some(path) = path_arg(lua, &args, index)
                && let Err(e) = c.check_write(&path)
            {
                return fail(lua, &e);
            }
        }
        rename.call(args)
    })?;
    let c = Rc::clone(caps);
    wrap(lua, os, "tmpname", move |lua, tmpname, args| {
        let out: MultiValue = tmpname.call(args)?;
        if let Some(path) = path_arg(lua, &out, 0)
            && let Err(e) = c.check_write(&path)
        {
            // Lua 5.1 creates the file to reserve the name.
            let _ = std::fs::remove_file(&path);
            return Err(denied(&e));
        }
        Ok(out)
    })?;
    os.set(
        "exit",
        lua.create_function(|_, _: MultiValue| -> mlua::Result<()> {
            Err(denied(&Denied {
                capability: "exec",
                detail: "os.exit would end the program running this Lua; return or error instead"
                    .to_owned(),
            }))
        })?,
    )
}

/// `loadstring`, `load`, `loadfile`, and `dofile`: text only, and files
/// only where Lua may read.
fn install_loaders(lua: &Lua, globals: &Table, caps: &Rc<Capabilities>) -> mlua::Result<()> {
    let c = Rc::clone(caps);
    wrap(lua, globals, "loadstring", move |lua, loadstring, args| {
        if let Some(LuaValue::String(code)) = args.front()
            && is_binary(&code.as_bytes())
        {
            return fail(lua, &binary(&c));
        }
        loadstring.call(args)
    })?;
    let c = Rc::clone(caps);
    let loadstring: Function = globals.get("loadstring")?;
    wrap(lua, globals, "load", move |lua, load, args| {
        let Some(LuaValue::Function(reader)) = args.front() else {
            return load.call(args);
        };
        // Read the pieces here, so the first one can be checked.
        let mut code = Vec::new();
        loop {
            match reader.call::<LuaValue>(())? {
                LuaValue::String(piece) if !piece.as_bytes().is_empty() => {
                    code.extend_from_slice(&piece.as_bytes());
                }
                _ => break,
            }
        }
        if is_binary(&code) {
            return fail(lua, &binary(&c));
        }
        let name = args.get(1).cloned().unwrap_or(LuaValue::Nil);
        loadstring.call((lua.create_string(&code)?, name))
    })?;
    let c = Rc::clone(caps);
    globals.set(
        "loadfile",
        lua.create_function(move |lua, path: Option<String>| {
            match load_file(lua, &c, path.as_deref()) {
                Ok(f) => Ok(MultiValue::from_vec(vec![LuaValue::Function(f)])),
                Err(message) => Ok(MultiValue::from_vec(vec![
                    LuaValue::Nil,
                    LuaValue::String(lua.create_string(message)?),
                ])),
            }
        })?,
    )?;
    let c = Rc::clone(caps);
    globals.set(
        "dofile",
        lua.create_function(move |lua, path: Option<String>| {
            let f = load_file(lua, &c, path.as_deref()).map_err(mlua::Error::runtime)?;
            f.call::<MultiValue>(())
        })?,
    )
}

fn is_binary(code: &[u8]) -> bool {
    code.first() == Some(&0x1b)
}

fn binary(caps: &Capabilities) -> Denied {
    caps.check_native("a precompiled chunk")
        .err()
        .unwrap_or_else(|| Denied {
            capability: "native",
            detail: String::new(),
        })
}

/// Reads and compiles a Lua source file that `caps` lets Lua read.
fn load_file(lua: &Lua, caps: &Capabilities, path: Option<&str>) -> Result<Function, String> {
    let Some(path) = path else {
        return Err(Denied {
            capability: "fs.read",
            detail: "reading Lua from standard input needs read = true".to_owned(),
        }
        .to_string());
    };
    caps.check_read(Path::new(path))
        .map_err(|e| e.to_string())?;
    let code = std::fs::read(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    if is_binary(&code) {
        return Err(binary(caps).to_string());
    }
    lua.load(code)
        .set_name(format!("@{path}"))
        .set_mode(ChunkMode::Text)
        .into_function()
        .map_err(|e| crate::runtime::lua_message(&e))
}

/// `require`: Lua files where Lua may read; no C modules or `loadlib`.
fn install_package(lua: &Lua, package: &Table, caps: &Rc<Capabilities>) -> mlua::Result<()> {
    let loaders: Table = package.get("loaders")?;
    let c = Rc::clone(caps);
    let pkg = package.clone();
    loaders.raw_set(
        2,
        lua.create_function(move |lua, name: String| {
            let template: String = pkg.get("path")?;
            let file = name.replace('.', std::path::MAIN_SEPARATOR_STR);
            let mut tried = String::new();
            for candidate in template.split(';').filter(|t| !t.is_empty()) {
                let path = candidate.replace('?', &file);
                if !Path::new(&path).is_file() {
                    let _ = write!(tried, "\n\tno file '{path}'");
                    continue;
                }
                return match load_file(lua, &c, Some(&path)) {
                    Ok(f) => Ok(LuaValue::Function(f)),
                    Err(message) => Err(mlua::Error::runtime(format!(
                        "error loading module '{name}' from file '{path}':\n\t{message}"
                    ))),
                };
            }
            Ok(LuaValue::String(lua.create_string(&tried)?))
        })?,
    )?;
    for index in [3, 4] {
        let c = Rc::clone(caps);
        loaders.raw_set(
            index,
            lua.create_function(move |lua, name: String| {
                let message = format!(
                    "\n\tno C module '{name}': {}",
                    c.check_native("a C module")
                        .err()
                        .map_or_else(String::new, |e| e.to_string())
                );
                lua.create_string(message)
            })?,
        )?;
    }
    let c = Rc::clone(caps);
    package.set(
        "loadlib",
        lua.create_function(move |lua, _: MultiValue| {
            let message = c
                .check_native("package.loadlib")
                .err()
                .map_or_else(String::new, |e| e.to_string());
            Ok((LuaValue::Nil, lua.create_string(message)?, "open"))
        })?,
    )
}

/// Keeps `debug.getinfo` and `debug.traceback`; the rest reach other
/// functions' upvalues, the registry, and the hook.
fn trim_debug(lua: &Lua, debug: &Table) -> mlua::Result<()> {
    let names: Vec<String> = debug
        .pairs::<String, LuaValue>()
        .filter_map(Result::ok)
        .map(|(name, _)| name)
        .filter(|name| name != "getinfo" && name != "traceback")
        .collect();
    for name in names {
        debug.set(name, LuaValue::Nil)?;
    }
    let getinfo: Function = lua.load(GETINFO).set_name("=rex").eval()?;
    debug.set("getinfo", getinfo)
}

/// `debug.getinfo` without the function itself: what is on the stack may be
/// one that Lua gets only with a check around it. It is a call more than the
/// one it stands for, so a level counts from there.
const GETINFO: &str = r#"
local getinfo, running = debug.getinfo, coroutine.running
local type, tostring, tonumber, gsub = type, tostring, tonumber, string.gsub
return function(a, b, c)
  local thread, at, what = nil, a, b
  if type(a) == "thread" then thread, at, what = a, b, c end
  if thread == running() then thread = nil end
  what = gsub(what == nil and "nSlu" or tostring(what), "[f>]", "")
  if thread then return getinfo(thread, at, what) end
  local found = getinfo(tonumber(at) and tonumber(at) + 1 or at, what)
  return found
end"#;

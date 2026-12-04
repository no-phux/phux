//! The arguments of `rex.exec` and `rex.exec.start`: the command line and
//! the options table.

use std::process::Command;
use std::time::Duration;

use mlua::{Function, Lua, Table, Value as LuaValue};

use crate::runtime::State;

/// The options `rex.exec` knows; `rex.exec.start` adds a few.
const EXEC_OPTIONS: &[&str] = &[
    "cwd",
    "env",
    "clear_env",
    "stdin",
    "timeout",
    "stdout",
    "stderr",
    "text",
];

/// Options shared by `rex.exec` and `rex.exec.start`.
pub(super) struct ExecOptions {
    pub(super) stdin: Option<Vec<u8>>,
    pub(super) keep_stdin: bool,
    pub(super) timeout: Option<Duration>,
    pub(super) stdout: SinkSpec,
    pub(super) stderr: SinkSpec,
    pub(super) detach: bool,
}

pub(super) enum SinkSpec {
    Capture,
    Discard,
    Callback(Function),
}

pub(super) fn argv_list(argv: &LuaValue) -> mlua::Result<Vec<String>> {
    let LuaValue::Table(t) = argv else {
        return Err(mlua::Error::runtime(format!(
            "argv must be a table of strings, got {}",
            argv.type_name()
        )));
    };
    let len = t.raw_len();
    let mut out = Vec::with_capacity(len);
    for pair in t.pairs::<LuaValue, LuaValue>() {
        let (k, _) = pair?;
        if !matches!(k, LuaValue::Integer(_) | LuaValue::Number(_)) {
            return Err(mlua::Error::runtime(
                "argv must be a list of strings, not a table with names",
            ));
        }
    }
    for item in t.sequence_values::<LuaValue>() {
        match item? {
            LuaValue::String(s) => out.push(s.to_string_lossy()),
            LuaValue::Integer(n) => out.push(n.to_string()),
            LuaValue::Number(n) => out.push(crate::api::number_text(n)),
            other => {
                return Err(mlua::Error::runtime(format!(
                    "argv must be a table of strings, got a {} in it",
                    other.type_name()
                )));
            }
        }
    }
    if out.is_empty() {
        return Err(mlua::Error::runtime("argv is empty"));
    }
    Ok(out)
}

pub(super) fn options(
    lua: &Lua,
    state: &State,
    opts: Option<&Table>,
    start: bool,
    cmd: &mut Command,
) -> mlua::Result<ExecOptions> {
    let mut out = ExecOptions {
        stdin: None,
        keep_stdin: false,
        timeout: None,
        stdout: SinkSpec::Capture,
        stderr: SinkSpec::Capture,
        detach: false,
    };
    let Some(opts) = opts else { return Ok(out) };
    let mut pairs = opts
        .pairs::<String, LuaValue>()
        .collect::<mlua::Result<Vec<_>>>()?;
    // `env` applies on top of `clear_env`, whatever order the table lists.
    pairs.sort_by_key(|(key, _)| key != "clear_env");
    for (key, value) in pairs {
        let known = EXEC_OPTIONS.contains(&key.as_str())
            || (start && START_OPTIONS.contains(&key.as_str()));
        if !known {
            state.warn(
                crate::runtime::caller(lua),
                format!("rex.exec: option {key:?} is not supported by this version of Rex and was ignored"),
            );
            continue;
        }
        apply_option(&key, value, start, cmd, &mut out)?;
    }
    Ok(out)
}

fn apply_option(
    key: &str,
    value: LuaValue,
    start: bool,
    cmd: &mut Command,
    out: &mut ExecOptions,
) -> mlua::Result<()> {
    match (key, value) {
        ("cwd", LuaValue::String(dir)) => {
            cmd.current_dir(expand_home(&dir.to_string_lossy()));
        }
        ("env", LuaValue::Table(env)) => {
            for pair in env.pairs::<String, LuaValue>() {
                let (name, value) = pair?;
                match value {
                    LuaValue::Boolean(false) => {
                        cmd.env_remove(&name);
                    }
                    LuaValue::String(s) => {
                        cmd.env(&name, s.to_string_lossy());
                    }
                    LuaValue::Integer(n) => {
                        cmd.env(&name, n.to_string());
                    }
                    LuaValue::Number(n) => {
                        cmd.env(&name, crate::api::number_text(n));
                    }
                    other => {
                        return Err(mlua::Error::runtime(format!(
                            "env {name} must be a string or false, got {}",
                            other.type_name()
                        )));
                    }
                }
            }
        }
        ("clear_env", LuaValue::Boolean(true)) => {
            cmd.env_clear();
        }
        ("stdin", LuaValue::String(s)) => out.stdin = Some(s.as_bytes().to_vec()),
        ("stdin", LuaValue::Boolean(true)) if start => out.keep_stdin = true,
        ("stdin", other) => {
            return Err(mlua::Error::runtime(format!(
                "stdin must be a string or true, got {}",
                other.type_name()
            )));
        }
        ("timeout", LuaValue::Integer(n)) if n > 0 => {
            out.timeout = Some(Duration::from_secs(n.unsigned_abs()));
        }
        ("timeout", LuaValue::Number(n)) if n > 0.0 => {
            out.timeout = Some(Duration::from_secs_f64(n));
        }
        ("timeout", other) => {
            return Err(mlua::Error::runtime(format!(
                "timeout must be more than zero, got {other:?}"
            )));
        }
        ("stdout" | "stderr", value) => {
            let spec = match value {
                LuaValue::Boolean(false) => SinkSpec::Discard,
                LuaValue::Function(f) if start => SinkSpec::Callback(f),
                _ => SinkSpec::Capture,
            };
            if key == "stdout" {
                out.stdout = spec;
            } else {
                out.stderr = spec;
            }
        }
        ("detach", LuaValue::Boolean(b)) => out.detach = b,
        _ => {}
    }
    Ok(())
}

/// `~` and `~/x` are the home directory, as in a shell.
fn expand_home(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if path == "~" {
        return home;
    }
    path.strip_prefix("~/")
        .map_or_else(|| path.to_owned(), |rest| format!("{home}/{rest}"))
}

const START_OPTIONS: &[&str] = &["detach"];

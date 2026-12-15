//! Script-only functions: `rex.on`, `rex.wait`, `rex.sleep`, `rex.stop`,
//! `rex.after`, `rex.every`, and the values `rex.args`, `rex.session_id`,
//! `rex.block_id`. A configuration file doesn't have these names.

use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Lua, MultiValue, Table, UserData, UserDataMethods, Value as LuaValue};
use serde_json::Value;

use super::at_load;
use crate::host::{HostEvent, Level};
use crate::runtime::{Handler, Inbox, State, Timer};

/// The most timers a script may have at once.
const MAX_TIMERS: usize = 1024;

/// What `rex.stop` raises to unwind the script.
pub(crate) const STOP: &str = "\u{1}rex.stop";

pub(super) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    rex.set(
        "args",
        crate::json::to_lua(lua, &Value::Object(state.options.args.clone()))?,
    )?;
    rex.set("session_id", state.options.session_id.as_deref())?;
    rex.set("block_id", state.options.block_id.as_deref())?;
    let st = Rc::clone(state);
    rex.set(
        "on",
        lua.create_function(move |lua, (event, func): (String, Function)| {
            on(lua, &st, event, func)
        })?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "wait",
        lua.create_function(move |lua, args: MultiValue| wait(lua, &st, args))?,
    )?;
    rex.set(
        "sleep",
        lua.create_function(|_, seconds: f64| {
            if seconds > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(seconds));
            }
            Ok(())
        })?,
    )?;
    let st = Rc::clone(state);
    rex.set(
        "stop",
        lua.create_function(move |_, code: LuaValue| -> mlua::Result<()> {
            let code = match code {
                LuaValue::Nil => 0,
                LuaValue::Integer(n) => i32::try_from(n).unwrap_or(1),
                #[allow(clippy::cast_possible_truncation)]
                LuaValue::Number(n) if n.fract() == 0.0 => n as i32,
                other => {
                    return Err(mlua::Error::runtime(format!(
                        "rex.stop: code must be an integer, got {}",
                        other.type_name()
                    )));
                }
            };
            st.stop.set(Some(code));
            Err(mlua::Error::runtime(STOP))
        })?,
    )?;
    for (name, repeat) in [("after", false), ("every", true)] {
        let st = Rc::clone(state);
        rex.set(
            name,
            lua.create_function(move |lua, (seconds, func): (f64, Function)| {
                timer(lua, &st, seconds, func, repeat)
            })?,
        )?;
    }
    Ok(())
}

fn start_listening(state: &State) -> mlua::Result<()> {
    if !state.listening.get() {
        state
            .host
            .listen(&state.listen.borrow(), state.sink())
            .map_err(|e| mlua::Error::runtime(e.to_string()))?;
        state.listening.set(true);
    }
    Ok(())
}

fn on(lua: &Lua, state: &State, event: String, func: Function) -> mlua::Result<()> {
    if !at_load(state) {
        return Err(mlua::Error::runtime(
            "rex.on: handlers are registered while the script loads",
        ));
    }
    start_listening(state)?;
    state.handlers.borrow_mut().push(Handler {
        event,
        func: lua.create_registry_value(func)?,
    });
    Ok(())
}

/// Whether an event matches a `rex.wait` filter table.
fn matches_table(lua: &Lua, event: &HostEvent, filter: &Table) -> bool {
    filter.pairs::<String, LuaValue>().all(|pair| {
        let Ok((key, want)) = pair else { return false };
        let got = match key.as_str() {
            "session_id" if !event.fields.contains_key("session_id") => {
                event.session_id.clone().map(Value::String)
            }
            "block_id" if !event.fields.contains_key("block_id") => {
                event.block_id.clone().map(Value::String)
            }
            _ => event.fields.get(&key).cloned(),
        };
        let want = crate::json::to_json(&want).ok();
        let _ = lua;
        got == want
    })
}

fn event_values(lua: &Lua, event: &HostEvent) -> mlua::Result<(LuaValue, Table)> {
    let ev = crate::json::to_lua(lua, &Value::Object(event.fields.clone()))?;
    let mut scope = crate::host::Scope::new(crate::host::Origin::Event);
    scope.session_id.clone_from(&event.session_id);
    scope.block_id.clone_from(&event.block_id);
    Ok((ev, super::ctx_table(lua, &scope)?))
}

fn wait_args(args: MultiValue) -> mlua::Result<(String, LuaValue, Option<f64>)> {
    let mut args = args.into_iter();
    let name = match args.next() {
        Some(LuaValue::String(s)) => s.to_string_lossy(),
        other => {
            return Err(mlua::Error::runtime(format!(
                "rex.wait: name must be a string, got {}",
                other.map_or("nil", |v| v.type_name())
            )));
        }
    };
    let (filter, timeout) = match (args.next(), args.next()) {
        (Some(LuaValue::Number(t)), None) => (LuaValue::Nil, Some(t)),
        (Some(LuaValue::Integer(t)), None) =>
        {
            #[allow(clippy::cast_precision_loss)]
            (LuaValue::Nil, Some(t as f64))
        }
        (filter, timeout) => (
            filter.unwrap_or(LuaValue::Nil),
            timeout.and_then(|t| t.as_f64()),
        ),
    };
    if !matches!(
        filter,
        LuaValue::Nil | LuaValue::Table(_) | LuaValue::Function(_)
    ) {
        return Err(mlua::Error::runtime(format!(
            "rex.wait: filter must be a table or a function, got {}",
            filter.type_name()
        )));
    }
    Ok((name, filter, timeout))
}

fn wait(lua: &Lua, state: &State, args: MultiValue) -> mlua::Result<MultiValue> {
    let (name, filter, timeout) = wait_args(args)?;
    start_listening(state)?;
    let deadline = timeout.map(|t| Instant::now() + Duration::from_secs_f64(t.max(0.0)));
    loop {
        let remaining = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        if remaining.is_some_and(|r| r.is_zero()) {
            return super::fail(lua, "timeout");
        }
        let message = state.inbox.recv_timeout(
            remaining
                .unwrap_or(Duration::from_millis(250))
                .min(Duration::from_millis(250)),
        );
        match message {
            Ok(Inbox::Event(event)) => {
                if event.name == name && filter_accepts(lua, &event, &filter)? {
                    let (ev, ctx) = event_values(lua, &event)?;
                    return Ok(MultiValue::from_vec(vec![ev, LuaValue::Table(ctx)]));
                }
                state.pending.borrow_mut().push_back(event);
            }
            Ok(Inbox::Output {
                handle,
                stderr,
                chunk,
            }) => {
                state.output.borrow_mut().push_back((handle, stderr, chunk));
            }
            Err(_) => {}
        }
    }
}

fn filter_accepts(lua: &Lua, event: &HostEvent, filter: &LuaValue) -> mlua::Result<bool> {
    Ok(match filter {
        LuaValue::Table(t) => matches_table(lua, event, t),
        LuaValue::Function(f) => {
            let (ev, ctx) = event_values(lua, event)?;
            f.call::<LuaValue>((ev, ctx))?.as_boolean().unwrap_or(false)
        }
        _ => true,
    })
}

/// The handle `rex.after` and `rex.every` return.
struct TimerHandle {
    id: u64,
    state: Rc<State>,
}

impl UserData for TimerHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("cancel", |_, this, ()| {
            this.state.timers.borrow_mut().retain(|t| t.id != this.id);
            Ok(())
        });
        methods.add_method("active", |_, this, ()| {
            Ok(this.state.timers.borrow().iter().any(|t| t.id == this.id))
        });
    }
}

fn timer(
    lua: &Lua,
    state: &Rc<State>,
    seconds: f64,
    func: Function,
    repeat: bool,
) -> mlua::Result<LuaValue> {
    let name = if repeat { "every" } else { "after" };
    if !seconds.is_finite() || seconds < 0.0 || (repeat && seconds <= 0.0) {
        return Err(mlua::Error::runtime(format!(
            "rex.{name}: seconds must be greater than zero, got {seconds}"
        )));
    }
    if state.timers.borrow().len() >= MAX_TIMERS {
        state.stop.set(Some(1));
        state.host.log(
            Level::Error,
            &format!("rex.{name}: a script can have at most {MAX_TIMERS} timers"),
        );
        return Err(mlua::Error::runtime(STOP));
    }
    let id = state.next_id();
    let period = Duration::from_secs_f64(seconds);
    state.timers.borrow_mut().push(Timer {
        id,
        due: Instant::now() + period,
        every: repeat.then_some(period),
        func: Rc::new(lua.create_registry_value(func)?),
    });
    Ok(LuaValue::UserData(lua.create_userdata(TimerHandle {
        id,
        state: Rc::clone(state),
    })?))
}

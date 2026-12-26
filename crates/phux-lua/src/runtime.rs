//! The Lua state, what a file declared, and the work running in it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;

use mlua::{Function, Lua, Table, Value as LuaValue};
use serde_json::Value;

use crate::exec::Children;
use crate::host::{Args, Host, Level, Listen, Origin, Scope};
use crate::json;
use crate::keys::KeySpec;

mod budget;
#[cfg(feature = "decision-inbox")]
pub(crate) use budget::Meter;
mod script;
mod types;

pub use budget::{Budget, Exceeded};
pub use types::*;

/// Keep module locations relative to the file that added the search path.
struct SourceDir(PathBuf);

/// A Lua state with the `rex` API, and what its files declared.
pub struct Runtime {
    lua: Lua,
    state: Rc<State>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// An action as the palette and `phux lua actions` show it.
/// Serialization is the CLI listing, without palette and key-repeat metadata.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ActionInfo {
    /// Name.
    pub name: String,
    /// Title.
    pub title: String,
    /// Description.
    pub description: Option<String>,
    /// Category.
    pub category: String,
    /// Keywords.
    #[serde(skip)]
    pub keywords: Option<String>,
    /// Argument schema.
    pub args: Option<Value>,
    /// Repeats while held.
    #[serde(skip)]
    pub repeats: bool,
    /// Where it was defined.
    pub source: Option<String>,
}

/// A binding as a client's keymap needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingInfo {
    /// The key.
    pub key: KeySpec,
    /// The action it runs, or `None` for a Lua function.
    pub action: Option<String>,
    /// The action's arguments.
    pub args: Option<Value>,
    /// Where it was bound.
    pub source: Option<String>,
    /// Pass to [`Runtime::press`] for a function binding.
    pub id: u64,
}

impl Runtime {
    /// A fresh Lua state with the `rex` API for `kind`.
    ///
    /// # Errors
    ///
    /// When Lua can't build the API tables.
    pub fn new(kind: Kind, host: Rc<dyn Host>, options: Options) -> mlua::Result<Self> {
        // Rex gives plugins the whole standard library, `debug` included:
        // plugins find their own files with `debug.getinfo`. mlua leaves
        // `debug` out of its safe set, so this needs the unsafe constructor.
        // SAFETY: the code loaded here is the user's own configuration and
        // the plugins they installed, which run with their privileges
        // anyway; no untrusted Lua is ever loaded into this state.
        #[allow(unsafe_code)]
        let lua = unsafe { Lua::unsafe_new_with(mlua::StdLib::ALL, mlua::LuaOptions::default()) };
        let (inbox_tx, inbox) = mpsc::channel();
        let listen = if options.listen_all {
            Listen::All
        } else {
            Listen::Sessions(options.session_id.iter().cloned().collect())
        };
        let meter = budget::Meter::new(options.budget);
        let base = std::env::current_dir().unwrap_or_default();
        let caps = Rc::new(options.capabilities.clone().resolved(&base));
        let state = Rc::new(State {
            kind,
            loading: Cell::new(false),
            host,
            frames: RefCell::new(Vec::new()),
            bindings: RefCell::new(Vec::new()),
            unbound: RefCell::new(Vec::new()),
            modes: RefCell::new(Vec::new()),
            actions: RefCell::new(Vec::new()),
            settings: RefCell::new(Args::new()),
            hosts: RefCell::new(Vec::new()),
            handlers: RefCell::new(Vec::new()),
            timers: RefCell::new(Vec::new()),
            diagnostics: RefCell::new(Vec::new()),
            stop: Cell::new(None),
            depth: Cell::new(0),
            next_id: Cell::new(0),
            inbox_tx,
            inbox,
            pending: RefCell::new(VecDeque::new()),
            output: RefCell::new(VecDeque::new()),
            procs: RefCell::new(Vec::new()),
            listen: RefCell::new(listen),
            listening: Cell::new(false),
            options,
            deadline: Cell::new(None),
            meter,
            caps,
        });
        crate::api::install(&lua, &state)?;
        if state.options.reserve_stdout {
            // Keep the redirection local to this Lua state. Lua 5.1's print
            // writes to C stdout directly, bypassing io.output.
            let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
            lua.load("io.stdout = io.output(...); print = function() end")
                .call::<()>(null)?;
        } else if kind == Kind::Script {
            // A script runs for long, and C holds back what is for a pipe or a
            // file until it has 4 KB of it.
            lua.load("io.stdout:setvbuf('line')").exec()?;
        }
        if let Some(dir) = &state.options.rex_bin {
            point_getenv(&lua, dir)?;
        }
        crate::sandbox::install(&lua, &state.caps)?;
        state.meter.install(&lua, state.options.load_budget)?;
        Ok(Self { lua, state })
    }

    /// The Lua state, for tests and embedding.
    #[must_use]
    pub const fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Runs a configuration file from top to bottom. An error stops the file
    /// where it happened; what it declared before stays.
    ///
    /// # Errors
    ///
    /// The Lua error that stopped the file, with its location.
    pub fn load_file(&self, path: &Path) -> Result<(), RunError> {
        self.add_search_dir(path.parent());
        let chunk = self.chunk(self.lua.load(path.to_path_buf()));
        self.load_chunk(chunk)
    }

    /// Runs configuration text named `name` from top to bottom.
    ///
    /// # Errors
    ///
    /// The Lua error that stopped it.
    pub fn load_str(&self, name: &str, code: &str) -> Result<(), RunError> {
        let chunk = self.chunk(self.lua.load(code).set_name(format!("@{name}")));
        self.load_chunk(chunk)
    }

    /// Holds a file the host loads to text, unless the Lua may load native
    /// code anyway.
    pub(crate) fn chunk<'a>(&self, chunk: mlua::chunk::Chunk<'a>) -> mlua::chunk::Chunk<'a> {
        if self.state.caps.is_all() {
            return chunk;
        }
        chunk.set_mode(mlua::chunk::ChunkMode::Text)
    }

    fn load_chunk(&self, chunk: mlua::chunk::Chunk<'_>) -> Result<(), RunError> {
        self.state.loading.set(true);
        self.start_budget();
        self.push_frame(Scope::new(Origin::Script), None, false);
        let result = chunk.exec();
        self.pop_frame();
        self.end_budget();
        self.state.loading.set(false);
        result.map_err(|e| self.report(&e))
    }

    /// Starts the load budget, if there is one: the meter stops Lua that
    /// runs past it, and `rex.exec` stops waiting.
    fn start_budget(&self) {
        if let Some(budget) = self.state.options.load_budget {
            let deadline = self.state.meter.start_deadline(budget);
            self.state.deadline.set(Some(deadline));
        }
    }

    fn end_budget(&self) {
        self.state.deadline.set(None);
        self.state.meter.end_deadline();
    }

    fn report(&self, error: &mlua::Error) -> RunError {
        let run_error = self.state.run_error(error);
        self.state.diagnostics.borrow_mut().push(Diagnostic {
            level: Level::Error,
            source: None,
            message: run_error.to_string(),
        });
        run_error
    }

    fn add_search_dir(&self, dir: Option<&Path>) {
        // A bare `init.lua` has an empty parent but needs `./?/init.lua` too.
        let dir = dir
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        self.lua.set_app_data(SourceDir(dir.to_owned()));
        let Ok(package) = self.lua.globals().get::<Table>("package") else {
            return;
        };
        let path: String = package.get("path").unwrap_or_default();
        let dir = dir.display();
        let entry = format!("{dir}/?.lua;{dir}/?/init.lua;");
        if !path.contains(&entry) {
            let _ = package.set("path", format!("{entry}{path}"));
        }
    }

    /// Problems reported while loading or running.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.state.diagnostics.borrow().clone()
    }

    /// The actions defined so far, in order, the later of two with one name.
    #[must_use]
    pub fn actions(&self) -> Vec<ActionInfo> {
        self.state
            .actions
            .borrow()
            .iter()
            .map(|a| a.info.clone())
            .collect()
    }

    /// Look up one declaration without copying the rest of the palette.
    #[must_use]
    pub fn action(&self, name: &str) -> Option<ActionInfo> {
        self.state.action(name).map(|a| a.info.clone())
    }

    pub(crate) fn has_action(&self, name: &str) -> bool {
        self.state.action(name).is_some()
    }

    /// The bindings made so far, in order. The newest binding for a key wins.
    #[must_use]
    pub fn bindings(&self) -> Vec<BindingInfo> {
        self.state
            .bindings
            .borrow()
            .iter()
            .map(|b| {
                let (action, args) = match &b.target {
                    Target::Action { name, args } => (Some(name.clone()), args.clone()),
                    Target::Function(_) => (None, None),
                };
                BindingInfo {
                    key: b.key.clone(),
                    action,
                    args,
                    source: b.source.clone(),
                    id: b.id,
                }
            })
            .collect()
    }

    /// Keys `rex.unbind` took away from the client's own defaults.
    #[must_use]
    pub fn unbound(&self) -> Vec<KeySpec> {
        self.state.unbound.borrow().clone()
    }

    /// Declared modes followed by modes implied by bindings, as in `rex.modes`.
    #[must_use]
    pub fn modes(&self) -> Vec<Mode> {
        self.state.all_modes()
    }

    /// Settings from `rex.set`, by dotted name.
    #[must_use]
    pub fn settings(&self) -> Args {
        self.state.settings.borrow().clone()
    }

    /// The session a script runs against, as `rex.session_id`.
    #[must_use]
    pub fn session_id(&self) -> Option<String> {
        self.state.options.session_id.clone()
    }

    /// Hosts from `rex.host`.
    #[must_use]
    pub fn hosts(&self) -> Vec<Value> {
        self.state.hosts.borrow().clone()
    }

    pub(crate) fn push_frame(
        &self,
        scope: Scope,
        queue: Option<Vec<(String, Args)>>,
        in_action: bool,
    ) {
        push_frame(&self.state, scope, queue, in_action);
    }

    fn pop_frame(&self) -> Option<Frame> {
        pop_frame(&self.state)
    }

    /// Runs an action defined with `rex.action`, then performs the client
    /// actions it queued, in order.
    ///
    /// # Errors
    ///
    /// When there is no such action, its arguments don't fit, its code
    /// raised an error, or a queued client action failed.
    pub fn run_action(&self, name: &str, args: Args, scope: &Scope) -> Result<Value, RunError> {
        run_action(&self.lua, &self.state, name, args, scope)
    }

    /// Calls the function bindings for `key`, newest first, until one
    /// returns `true`. Returns whether one did.
    ///
    /// # Errors
    ///
    /// The error a function raised; older functions are not tried then.
    pub fn press(&self, id: u64, scope: &Scope, prefix: &[String]) -> Result<bool, RunError> {
        self.press_matching(|b| b.id == id, scope, prefix)
    }

    pub(crate) fn press_matching(
        &self,
        matches: impl Fn(&Binding) -> bool,
        scope: &Scope,
        prefix: &[String],
    ) -> Result<bool, RunError> {
        let bindings = self.state.bindings.borrow();
        let Some(binding) = bindings.iter().rev().find(|b| matches(b)) else {
            return Ok(false);
        };
        let key = binding.key.key();
        let funcs: Vec<Function> = bindings
            .iter()
            .rev()
            .filter(|b| b.key == binding.key)
            .filter_map(|b| match &b.target {
                Target::Function(key) => self.lua.registry_value(key).ok(),
                Target::Action { .. } => None,
            })
            .collect();
        // A callback may unbind itself or register its replacement.
        drop(bindings);
        for func in funcs {
            let ctx = crate::api::ctx_table(&self.lua, scope).map_err(|e| self.report(&e))?;
            let ev = self.lua.create_table().map_err(|e| self.report(&e))?;
            let _ = ev.set("keybinding", key.as_str());
            if !prefix.is_empty() {
                let _ = ev.set("prefix", prefix.to_vec());
            }
            self.push_frame(scope.clone(), None, false);
            let result = func.call::<LuaValue>((ctx, ev));
            self.pop_frame();
            let handled = result.map_err(|e| self.report(&e))?;
            if matches!(handled, LuaValue::Boolean(true)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

pub(crate) fn push_frame(
    state: &State,
    scope: Scope,
    queue: Option<Vec<(String, Args)>>,
    in_action: bool,
) {
    state.meter.enter();
    state.frames.borrow_mut().push(Frame {
        scope,
        queue,
        children: Children::default(),
        in_action,
    });
}

/// Ends a frame, stopping the commands it started that weren't detached.
pub(crate) fn pop_frame(state: &State) -> Option<Frame> {
    let mut frame = state.frames.borrow_mut().pop()?;
    state.meter.leave();
    frame.children.stop_all();
    Some(frame)
}

fn checked_action(lua: &Lua, state: &State, name: &str, args: &Args) -> Result<Function, RunError> {
    let action = state
        .action(name)
        .ok_or_else(|| RunError::UnknownAction(name.to_owned()))?;
    if let Some(schema) = &action.info.args {
        crate::args::check(schema, args).map_err(RunError::BadArgs)?;
    }
    lua.registry_value(&action.run)
        .map_err(|e| RunError::Lua(lua_message(&e)))
}

/// Runs a defined action; shared by [`Runtime::run_action`] and `rex.invoke`.
pub(crate) fn run_action(
    lua: &Lua,
    state: &State,
    name: &str,
    args: Args,
    scope: &Scope,
) -> Result<Value, RunError> {
    let run = checked_action(lua, state, name, &args)?;
    let depth = state.depth.get();
    if depth >= 16 {
        return Err(RunError::Lua(format!(
            "rex.invoke: recursion limit 16 exceeded invoking {name:?}"
        )));
    }
    state.depth.set(depth + 1);
    let ctx = crate::api::ctx_table(lua, scope).map_err(|e| RunError::Lua(lua_message(&e)));
    let lua_args =
        json::to_lua(lua, &Value::Object(args)).map_err(|e| RunError::Lua(lua_message(&e)));
    let result = ctx.and_then(|ctx| {
        let lua_args = lua_args?;
        push_frame(state, scope.clone(), Some(Vec::new()), true);
        let out = run.call::<LuaValue>((ctx, lua_args));
        let frame = pop_frame(state);
        let value = out.map_err(|e| state.run_error(&e))?;
        Ok((value, frame.and_then(|f| f.queue).unwrap_or_default()))
    });
    state.depth.set(depth);
    let (value, queued) = result?;
    for (action, args) in queued {
        state
            .host
            .perform(&action, args, scope)
            .map_err(|e| RunError::Client(format!("{action}: {e}")))?;
    }
    Ok(match value {
        LuaValue::Nil | LuaValue::Boolean(true) => Value::Null,
        other => json::to_json(&other).map_err(|e| RunError::Lua(e.to_string()))?,
    })
}

/// The message of a Lua error, without mlua's traceback decoration.
pub(crate) fn lua_message(error: &mlua::Error) -> String {
    let message: &str = match error {
        mlua::Error::CallbackError { cause, .. } => return lua_message(cause),
        mlua::Error::RuntimeError(message) | mlua::Error::SyntaxError { message, .. } => message,
        other => &other.to_string(),
    };
    message
        .split_once("\nstack traceback:")
        .map_or(message, |(head, _)| head)
        .to_owned()
}

/// Makes `os.getenv("REX_BIN_DIR")` name `dir`, where phux's `rex` is.
fn point_getenv(lua: &Lua, dir: &Path) -> mlua::Result<()> {
    let os: Table = lua.globals().get("os")?;
    let getenv: Function = os.get("getenv")?;
    let dir = dir.to_string_lossy().into_owned();
    let pointed = lua.create_function(move |lua, name: LuaValue| {
        if let LuaValue::String(s) = &name
            && s.as_bytes().as_ref() == crate::shim::REX_BIN_DIR.as_bytes()
        {
            return Ok(LuaValue::String(lua.create_string(&dir)?));
        }
        getenv.call::<LuaValue>(name)
    })?;
    os.set("getenv", pointed)
}

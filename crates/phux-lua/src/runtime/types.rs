//! What a file declares, what a script ends with, and the state the `rex`
//! API shares.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use mlua::{Lua, RegistryKey};
use serde_json::Value;

use crate::caps::Capabilities;
use crate::exec::Children;
use crate::host::{Args, EventSink, Host, HostEvent, Level, Listen, Origin, Scope};
use crate::keys::KeySpec;

use super::budget::{Budget, Meter};

/// What the runtime runs: a configuration file or a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A configuration file: its bindings and actions stay loaded.
    Config,
    /// A script run once, like `rex do script.lua`.
    Script,
}

/// Where a script runs and what it was given.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Extra directories `require` searches, before the defaults.
    pub search: Vec<PathBuf>,
    /// The script's arguments, as `rex.args`.
    pub args: Args,
    /// The session the script runs against, as `rex.session_id`.
    pub session_id: Option<String>,
    /// The block the script runs against, as `rex.block_id`.
    pub block_id: Option<String>,
    /// Hear every session, including later ones.
    pub listen_all: bool,
    /// Stop after this long once the top level has run.
    pub run_for: Option<Duration>,
    /// Stop at the first failed handler.
    pub fail_fast: bool,
    /// Reserve stdout for the host's machine-readable result.
    pub reserve_stdout: bool,
    /// Stop loading a file that runs longer than this: its Lua, and any
    /// command it waits on.
    pub load_budget: Option<Duration>,
    /// The directory of the `rex` command plugins run (see [`crate::shim`]):
    /// Lua reads it from `os.getenv("REX_BIN_DIR")`, and the commands it
    /// starts get it.
    pub rex_bin: Option<PathBuf>,
    /// Limits on instructions and memory; none by default, as in Rex.
    pub budget: Budget,
    /// What the Lua may reach outside its state; everything by default, as
    /// in Rex. A host loading a plugin passes the plugin's own.
    pub capabilities: Capabilities,
}

impl Options {
    /// These options, with phux's `rex` command for plugins that run one.
    #[cfg(feature = "phux")]
    #[must_use]
    pub fn with_rex_bin(mut self) -> Self {
        self.rex_bin = crate::shim::install();
        self
    }
}

/// A problem found while loading, reported at the line that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// `warn` or `error`.
    pub level: Level,
    /// Where, such as `init.lua:4`, when known.
    pub source: Option<String>,
    /// What went wrong.
    pub message: String,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.source {
            Some(source) => write!(f, "{} {source}: {}", self.level.as_str(), self.message),
            None => write!(f, "{} {}", self.level.as_str(), self.message),
        }
    }
}

/// What a key is bound to.
#[derive(Debug)]
pub(crate) enum Target {
    /// An action by name, with its arguments.
    Action {
        /// The action name: one from `rex.action`, or a client action.
        name: String,
        /// Its arguments.
        args: Option<Value>,
    },
    /// A Lua function, called as `fn(ctx, ev)`.
    Function(RegistryKey),
}

/// One `rex.bind`.
#[derive(Debug)]
pub(crate) struct Binding {
    /// The key, parsed.
    pub key: KeySpec,
    /// What it does.
    pub target: Target,
    /// Where it was bound, such as `init.lua:3`.
    pub source: Option<String>,
    pub(crate) id: u64,
}

/// One `rex.mode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    /// Its name.
    pub name: String,
    /// Whether keys not bound in the mode do nothing while it is on.
    pub exclusive: bool,
    /// Where it was declared.
    pub source: Option<String>,
}

/// One `rex.action`.
#[derive(Debug)]
pub(crate) struct Action {
    pub info: super::ActionInfo,
    pub(crate) run: RegistryKey,
}

/// A failed action, timer, handler, or script.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    /// No action has this name.
    #[error("unknown action {0:?}")]
    UnknownAction(String),
    /// The arguments don't fit the action's declaration.
    #[error("{0}")]
    BadArgs(String),
    /// The Lua code raised an error.
    #[error("{0}")]
    Lua(String),
    /// A queued client action failed.
    #[error("{0}")]
    Client(String),
    /// The work ran out of its [`Budget`]: the message names which.
    #[error("{0}")]
    Budget(String),
}

/// How a script ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptEnd {
    /// The exit status for `phux lua do`.
    pub code: i32,
    /// What the top level returned, when it ran to the end.
    pub result: Value,
    /// The error that stopped it, if any.
    pub error: Option<String>,
}

/// Messages the script's loop waits on.
#[derive(Debug)]
pub(crate) enum Inbox {
    Event(HostEvent),
    Output {
        handle: u64,
        stderr: bool,
        chunk: Vec<u8>,
    },
}

/// One `rex.on` handler.
#[derive(Debug)]
pub(crate) struct Handler {
    pub(crate) event: String,
    pub(crate) func: RegistryKey,
}

/// One timer from `rex.after` or `rex.every`.
#[derive(Debug)]
pub(crate) struct Timer {
    pub(crate) id: u64,
    pub(crate) due: Instant,
    pub(crate) every: Option<Duration>,
    pub(crate) func: Rc<RegistryKey>,
}

/// Work in progress: an action, handler, timer, or a script's top level.
#[derive(Debug)]
pub(crate) struct Frame {
    pub(crate) scope: Scope,
    /// Client actions queued by an action; `None` where queueing performs
    /// at once (scripts) or is refused (handlers).
    pub(crate) queue: Option<Vec<(String, Args)>>,
    pub(crate) children: Children,
    pub(crate) in_action: bool,
}

/// Everything the `rex` functions share.
pub(crate) struct State {
    pub(crate) kind: Kind,
    pub(crate) loading: Cell<bool>,
    pub(crate) host: Rc<dyn Host>,
    pub(crate) frames: RefCell<Vec<Frame>>,
    pub(crate) bindings: RefCell<Vec<Binding>>,
    pub(crate) unbound: RefCell<Vec<KeySpec>>,
    pub(crate) modes: RefCell<Vec<Mode>>,
    pub(crate) actions: RefCell<Vec<Action>>,
    pub(crate) settings: RefCell<Args>,
    pub(crate) hosts: RefCell<Vec<Value>>,
    pub(crate) handlers: RefCell<Vec<Handler>>,
    pub(crate) timers: RefCell<Vec<Timer>>,
    pub(crate) diagnostics: RefCell<Vec<Diagnostic>>,
    pub(crate) stop: Cell<Option<i32>>,
    pub(crate) depth: Cell<u32>,
    pub(crate) next_id: Cell<u64>,
    pub(crate) inbox_tx: Sender<Inbox>,
    pub(crate) inbox: Receiver<Inbox>,
    pub(crate) pending: RefCell<VecDeque<HostEvent>>,
    pub(crate) output: RefCell<VecDeque<(u64, bool, Vec<u8>)>>,
    pub(crate) procs: RefCell<Vec<Rc<crate::exec::Proc>>>,
    pub(crate) listen: RefCell<Listen>,
    pub(crate) listening: Cell<bool>,
    pub(crate) options: Options,
    /// When a budgeted load must stop.
    pub(crate) deadline: Cell<Option<Instant>>,
    /// Counts the work running now against [`Options::budget`].
    pub(crate) meter: Rc<Meter>,
    /// [`Options::capabilities`], resolved.
    pub(crate) caps: Rc<Capabilities>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl State {
    pub(crate) fn action(&self, name: &str) -> Option<std::cell::Ref<'_, Action>> {
        std::cell::Ref::filter_map(self.actions.borrow(), |actions| {
            actions.iter().rev().find(|a| a.info.name == name)
        })
        .ok()
    }

    pub(crate) fn all_modes(&self) -> Vec<Mode> {
        let mut modes = self.modes.borrow().clone();
        for binding in self.bindings.borrow().iter() {
            if let Some(name) = &binding.key.mode
                && !modes.iter().any(|mode| &mode.name == name)
            {
                modes.push(Mode {
                    name: name.clone(),
                    exclusive: false,
                    source: binding.source.clone(),
                });
            }
        }
        modes
    }

    pub(crate) fn next_id(&self) -> u64 {
        let id = self.next_id.get() + 1;
        self.next_id.set(id);
        id
    }

    /// The scope of the work running now.
    pub(crate) fn scope(&self) -> Scope {
        self.frames
            .borrow()
            .last()
            .map_or_else(|| Scope::new(Origin::Script), |f| f.scope.clone())
    }

    pub(crate) fn error(&self, source: Option<String>, message: impl Into<String>) {
        let message = message.into();
        self.host.log(Level::Error, &message);
        self.diagnostics.borrow_mut().push(Diagnostic {
            level: Level::Error,
            source,
            message,
        });
    }

    pub(crate) fn warn(&self, source: Option<String>, message: impl Into<String>) {
        let message = message.into();
        if let Some(source) = &source {
            self.host.log(Level::Warn, &format!("{source}: {message}"));
        } else {
            self.host.log(Level::Warn, &message);
        }
        self.diagnostics.borrow_mut().push(Diagnostic {
            level: Level::Warn,
            source,
            message,
        });
    }

    /// What stopped the work, naming the budget when one ran out.
    pub(crate) fn describe(&self, error: &mlua::Error) -> String {
        self.meter.exceeded(error).map_or_else(
            || crate::runtime::lua_message(error),
            |exceeded| exceeded.to_string(),
        )
    }

    /// The error a host sees for `error`.
    pub(crate) fn run_error(&self, error: &mlua::Error) -> RunError {
        self.meter.exceeded(error).map_or_else(
            || RunError::Lua(crate::runtime::lua_message(error)),
            |exceeded| RunError::Budget(exceeded.to_string()),
        )
    }

    pub(crate) fn sink(&self) -> EventSink {
        EventSink::new(self.inbox_tx.clone())
    }
}

/// `file:line` of the Lua code calling into Rust right now.
pub(crate) fn caller(lua: &Lua) -> Option<String> {
    (1..8).find_map(|level| {
        lua.inspect_stack(level, |debug| {
            let source = debug.source();
            let line = debug.current_line()?;
            let file = Path::new(source.source.as_deref()?.strip_prefix('@')?);
            let name = lua
                .app_data_ref::<super::SourceDir>()
                .and_then(|dir| file.strip_prefix(&dir.0).ok())
                .or_else(|| file.file_name().map(Path::new))
                .unwrap_or(file);
            Some(format!("{}:{line}", name.display()))
        })
        .flatten()
    })
}

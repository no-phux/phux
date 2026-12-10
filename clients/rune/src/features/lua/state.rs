//! The worker, what the file declared, and the window's half of each
//! request.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use phux_lua::client::ClientOp;
use phux_lua::keys::KeySpec;
use phux_lua::worker::{Connect, Job, Loaded, Request, Worker};
use phux_lua::{ApiError, Args, BindingInfo, Host, Level, Origin, Scope};
use serde_json::Value;

use super::PLUGIN;
use super::prompt::Asking;
use crate::desk::{Desk, NoticeKind};
use crate::keys::Keymap;
use crate::palette::{Item, Target};

/// A palette row's id: `lua:<action>`.
const ROW: &str = "lua:";

/// A key's id when the action's name alone can't run it (a function, or
/// arguments): `key:<key>`. Rex action names never hold a `:`.
const KEY: &str = "key:";

/// A client op the worker waits on, and where its result goes.
pub(super) type Op = (ClientOp, Sender<Result<Value, ApiError>>);

/// The window's Lua: its worker, what the file declared, and the requests
/// the window still owes an answer.
#[derive(Default)]
pub(crate) struct Lua {
    worker: Option<Worker>,
    pub(super) loaded: Option<Box<Loaded>>,
    /// The question on screen.
    pub(super) asking: Option<Asking>,
    /// Ops for the next connected poll, which has the `Tx` they need.
    pub(super) ops: Vec<Op>,
    /// Where an editor callback goes once its question is gone.
    pub(super) retired_edit: rune::TextEdit,
    pub(super) serial: u64,
}

impl std::fmt::Debug for Lua {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lua")
            .field("running", &self.worker.is_some())
            .field("loaded", &self.loaded.as_ref().map(|l| &l.path))
            .field("asking", &self.asking.is_some())
            .finish_non_exhaustive()
    }
}

/// The file `[lua] init` names, or `init.lua` beside `config.toml`.
fn init_path() -> Option<PathBuf> {
    let config = phux_config_core::loader::config_path();
    let file = phux_config_core::loader::load_client().ok()?;
    file.lua.init_path(config.parent()?)
}

pub(super) fn listen(desk: &mut Desk, waker: &rune::Waker) {
    if let Some(path) = init_path() {
        start(desk, path, waker.clone());
    }
}

/// Run `path` on a fresh worker, replacing any before it.
pub(super) fn start(desk: &mut Desk, path: PathBuf, waker: rune::Waker) {
    let connect: Connect = Box::new(|| Ok(Rc::new(super::host::Window) as Rc<dyn Host>));
    let worker = Worker::spawn(connect, Box::new(move || waker()));
    if worker.send(Job::Load(path)) {
        desk.features.lua.worker = Some(worker);
    }
}

/// Take every request the worker queued. True when any came.
pub(super) fn before_poll(desk: &mut Desk) -> bool {
    let mut changed = false;
    while let Some(request) = desk.features.lua.worker.as_ref().and_then(Worker::try_recv) {
        receive(desk, request);
        changed = true;
    }
    if desk.connection.client.is_none() {
        // No poll will run them; the worker must not wait for one.
        for (_, reply) in desk.features.lua.ops.drain(..) {
            let _ = reply.send(Err(ApiError::no_client("this window, while disconnected,")));
        }
    }
    changed | super::prompt::expire(desk)
}

fn receive(desk: &mut Desk, request: Request) {
    match request {
        Request::Loaded(loaded) => install(desk, loaded),
        Request::Client { op, reply, .. } => desk.features.lua.ops.push((op, reply)),
        Request::Prompt { prompt, reply, .. } => super::prompt::ask(desk, prompt, reply),
        Request::Log(level, message) => log(desk, level, &message),
        Request::Done {
            name,
            result: Err(error),
        } => desk.say(NoticeKind::Error, format!("{name}: {error}")),
        Request::Done { .. } => {}
    }
}

/// A loaded file: its rows and keys replace the last file's.
fn install(desk: &mut Desk, loaded: Box<Loaded>) {
    let file = loaded.path.display().to_string();
    for diagnostic in &loaded.diagnostics {
        crate::diag::note(crate::diag::EVENTS, &format!("lua: {file}: {diagnostic}"));
    }
    if let Some(error) = &loaded.error {
        desk.say(NoticeKind::Error, format!("Lua: {error}"));
    }
    desk.features.lua.loaded = Some(loaded);
    desk.reload_keys();
}

/// An error or warning shows; the rest goes to the event log.
fn log(desk: &mut Desk, level: Level, message: &str) {
    match level {
        Level::Error => desk.say(NoticeKind::Error, message),
        Level::Warn => desk.say(NoticeKind::Info, message),
        Level::Info | Level::Debug => {
            crate::diag::note(crate::diag::EVENTS, &format!("lua: {message}"));
        }
    }
}

/// A key the keymap can hold: no Rex mode, and one chord. Rune's own
/// sequences and modes live in `[rune.keys]`.
const fn single(key: &KeySpec) -> bool {
    key.mode.is_none() && key.chords.len() == 1
}

/// The id the keymap keeps for `binding`.
fn key_id(binding: &BindingInfo) -> String {
    match (&binding.action, &binding.args) {
        (Some(name), None) => name.clone(),
        _ => format!("{KEY}{}", binding.key.key()),
    }
}

/// The file's keys in the window's keymap: the newest binding for a chord
/// wins, `rex.unbind` frees a default, and `[rune.keys]` keeps its own.
pub(super) fn keys(desk: &Desk, keys: &mut Keymap) {
    let Some(loaded) = &desk.features.lua.loaded else {
        return;
    };
    for key in loaded.unbound.iter().filter(|key| single(key)) {
        keys.unbind_default(&key.key());
    }
    for binding in loaded.bindings.iter().filter(|b| single(&b.key)) {
        keys.bind_plugin(&binding.key.key(), PLUGIN, &key_id(binding));
    }
}

const fn scope(origin: Origin) -> Scope {
    Scope::new(origin)
}

fn args(binding: &BindingInfo) -> Args {
    binding
        .args
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The job a `key:<key>` id runs: the newest binding of that key.
fn key_job(loaded: &Loaded, key: &str) -> Option<Job> {
    let binding = loaded.bindings.iter().rev().find(|b| b.key.key() == key)?;
    let press = || Job::Press {
        key: binding.key.to_string(),
        scope: scope(Origin::Key),
        prefix: Vec::new(),
    };
    Some(
        binding
            .action
            .as_ref()
            .map_or_else(press, |name| Job::Action {
                name: name.clone(),
                args: args(binding),
                scope: scope(Origin::Key),
            }),
    )
}

/// A chord the keymap gave to Lua. True: the key is Lua's, run or not.
pub(super) fn press(desk: &mut Desk, id: &str) -> bool {
    let job = match id.strip_prefix(KEY) {
        None => Some(Job::Action {
            name: id.to_owned(),
            args: Args::new(),
            scope: scope(Origin::Key),
        }),
        Some(key) => (desk.features.lua.loaded.as_deref()).and_then(|l| key_job(l, key)),
    };
    match job {
        Some(job) => send(desk, job),
        None => desk.say(NoticeKind::Error, "The bound Lua key is gone."),
    }
    true
}

fn send(desk: &mut Desk, job: Job) {
    let sent = desk
        .features
        .lua
        .worker
        .as_ref()
        .is_some_and(|w| w.send(job));
    if !sent {
        desk.say(NoticeKind::Error, "Lua isn't running.");
    }
}

/// The file's actions, each with the keys that run it here.
pub(super) fn palette(desk: &Desk) -> Vec<Item> {
    let actions = desk.features.lua.loaded.iter().flat_map(|l| &l.actions);
    actions
        .map(|action| {
            let keys = desk.features.keys.plugin_hint(PLUGIN, &action.name);
            Item {
                title: action.title.clone(),
                detail: if keys.is_empty() {
                    "Lua".to_owned()
                } else {
                    keys
                },
                kind: "action",
                target: Target::Feature(format!("{ROW}{}", action.name)),
            }
        })
        .collect()
}

pub(super) fn palette_run(desk: &mut Desk, id: &str) -> bool {
    let Some(name) = id.strip_prefix(ROW) else {
        return false;
    };
    send(
        desk,
        Job::Action {
            name: name.to_owned(),
            args: Args::new(),
            scope: scope(Origin::Palette),
        },
    );
    true
}

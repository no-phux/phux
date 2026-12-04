//! Rex-compatible Lua in the terminal client (`docs/lua.md`).
//!
//! The file `[lua] init` names is read twice: here, without a server, for
//! the keymap and the palette; and on a [`Worker`] thread, against the
//! server, to run its actions. Lua actions ride the plugin-action path under
//! the plugin id [`PLUGIN`], so palette rows, which-key, and key merging
//! work as they do for manifest plugins. What only this client can do (focus,
//! zoom, a floating pane, a question) comes back as a [`Request`] the attach
//! loop answers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, PoisonError};

use phux_config::keybind::{ResolvedAction, Resolver, parse_chord_sequence};
use phux_config::plugin::actions::{PLUGIN_ACTION_NAME, PluginActionEntry};
use phux_config::{Action, Config, KeybindingsCfg, ParamAction};
use phux_lua::worker::{Job, Loaded, Request, Worker};
use phux_lua::{Answer, ApiError, Origin, Scope};
use serde_json::Value;

/// The plugin id Lua actions run under.
pub(crate) const PLUGIN: &str = "lua";

/// An action id that runs a key's Lua functions: `key:<key>`. Lua action
/// names are `[a-z0-9_]+`, so no action can collide.
const KEY_PREFIX: &str = "key:";

/// An action id that answers a question: `answer:<n>`.
const ANSWER_PREFIX: &str = "answer:";

/// The worker, once an attach starts it, and the file to (re)load.
struct Shared {
    worker: Option<Worker>,
    path: Option<PathBuf>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    worker: None,
    path: None,
});

/// Wakes the attach loop when the worker queued a [`Request`].
static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Questions waiting for an answer, by the number in `answer:<n>`.
static QUESTIONS: Mutex<BTreeMap<u64, Sender<Answer>>> = Mutex::new(BTreeMap::new());

static NEXT_QUESTION: AtomicU64 = AtomicU64::new(1);

/// A Lua file waits for a worker: [`start`] has work to do.
static WANTED: AtomicBool = AtomicBool::new(false);

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn questions() -> MutexGuard<'static, BTreeMap<u64, Sender<Answer>>> {
    QUESTIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Lua file `cfg` names, beside `config.toml` when relative.
fn init_path(cfg: &Config) -> Option<PathBuf> {
    let config = phux_config::loader::config_path();
    let dir = config.parent().unwrap_or_else(|| Path::new(""));
    cfg.lua.init_path(dir)
}

/// Read the Lua file `cfg` names for the keymap and palette. `None` when
/// there is no file. [`adopt`] has the worker load it once the settings
/// built from it are accepted.
#[must_use]
pub(crate) fn snapshot(cfg: &Config) -> Option<Loaded> {
    let path = init_path(cfg)?;
    let loaded = phux_lua::worker::inspect(&path);
    if let Some(error) = &loaded.error {
        tracing::warn!(file = %path.display(), %error, "lua: the file stopped with an error");
    }
    for diagnostic in &loaded.diagnostics {
        tracing::warn!(file = %path.display(), "lua: {diagnostic}");
    }
    Some(loaded)
}

/// Have the worker load the Lua file `cfg` names: settings built from it
/// took effect.
pub(crate) fn adopt(cfg: &Config) {
    if let Some(path) = init_path(cfg) {
        reload(path);
    }
}

/// Remember `path`, and have a running worker load it again.
fn reload(path: PathBuf) {
    let mut shared = shared();
    shared.path = Some(path.clone());
    let sent = shared
        .worker
        .as_ref()
        .map(|worker| worker.send(Job::Load(path)));
    drop(shared);
    match sent {
        Some(true) => {}
        Some(false) => tracing::warn!("lua: the Lua thread is gone; reattach to restart it"),
        None => WANTED.store(true, Ordering::Relaxed),
    }
}

/// Palette rows for the file's actions.
#[must_use]
pub(crate) fn entries(loaded: &Loaded) -> Vec<PluginActionEntry> {
    loaded
        .actions
        .iter()
        .map(|action| PluginActionEntry {
            plugin_id: PLUGIN.to_owned(),
            plugin_name: "Lua".to_owned(),
            action_id: action.name.clone(),
            title: action.title.clone(),
            keys: None,
        })
        .collect()
}

/// `value` as TOML: `null` has no TOML form, so it is dropped (Lua has no
/// `nil` in a table either).
fn to_toml(value: &Value) -> Option<toml::Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => n.as_i64().map_or_else(
            || toml::Value::Float(n.as_f64().unwrap_or_default()),
            toml::Value::Integer,
        ),
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(items) => toml::Value::Array(items.iter().filter_map(to_toml).collect()),
        Value::Object(map) => toml::Value::Table(
            map.iter()
                .filter_map(|(k, v)| Some((k.clone(), to_toml(v)?)))
                .collect(),
        ),
    })
}

/// `value` as JSON, for a binding's `input` going back to Lua.
fn to_json(value: &toml::Value) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn plugin_action(id: String, input: Option<toml::Value>) -> Action {
    let mut args = BTreeMap::from([
        ("plugin".to_owned(), toml::Value::String(PLUGIN.to_owned())),
        ("id".to_owned(), toml::Value::String(id)),
    ]);
    if let Some(input) = input {
        args.insert("input".to_owned(), input);
    }
    Action::Parameterized(ParamAction {
        action: PLUGIN_ACTION_NAME.to_owned(),
        args,
    })
}

/// Rex's `client.mode.enter { name }` and `client.mode.exit` as phux's own
/// `enter-mode` and `exit-mode`, which only the key resolver can run.
fn mode_action(name: &str, args: Option<&Value>) -> Option<Action> {
    match name {
        "client.mode.exit" => Some(Action::Bare("exit-mode".to_owned())),
        "client.mode.enter" => {
            let mode = args?.get("name")?.as_str()?;
            Some(Action::Parameterized(ParamAction {
                action: "enter-mode".to_owned(),
                args: BTreeMap::from([("name".to_owned(), toml::Value::String(mode.to_owned()))]),
            }))
        }
        _ => None,
    }
}

/// `rex.unbind` removes a key phux binds by default. A key `config.toml`
/// binds keeps its binding there, as every other Lua key does.
fn unbind_defaults(kb: &mut KeybindingsCfg, loaded: &Loaded) {
    if loaded.unbound.is_empty() {
        return;
    }
    let defaults =
        phux_config::parse_str(phux_config::DEFAULT_CONFIG_TOML, Path::new("default.toml"))
            .map(|cfg| cfg.keybindings)
            .unwrap_or_default();
    for key in &loaded.unbound {
        let keys = key.to_phux();
        let (table, shipped) = match &key.mode {
            Some(mode) => (kb.modes.get_mut(mode), defaults.modes.get(mode)),
            None => (Some(&mut kb.global), Some(&defaults.global)),
        };
        let Some(table) = table else { continue };
        if table.get(&keys).is_some() && table.get(&keys) == shipped.and_then(|s| s.get(&keys)) {
            table.remove(&keys);
        }
    }
}

/// Bind the file's keys into `kb`: a key without a mode into the global
/// table, a `mode/key` into that mode. `config.toml` wins: a key it binds or
/// unbinds stays as it is. The newest Lua binding for a key wins, as in Rex.
pub(crate) fn merge_bindings(kb: &mut KeybindingsCfg, loaded: &Loaded) {
    for mode in &loaded.modes {
        kb.mode_options
            .entry(mode.name.clone())
            .or_insert(phux_config::ModeOptions {
                exclusive: mode.exclusive,
            });
    }
    unbind_defaults(kb, loaded);
    let mut claimed = std::collections::HashSet::new();
    for binding in loaded.bindings.iter().rev() {
        let keys = binding.key.to_phux();
        let mode = binding.key.mode.clone();
        if !claimed.insert((mode.clone(), keys.clone())) {
            continue;
        }
        if parse_chord_sequence(&keys).is_ok_and(|sequence| kb.unbound.contains(&sequence)) {
            continue;
        }
        let action = binding.action.as_ref().map_or_else(
            || plugin_action(format!("{KEY_PREFIX}{}", binding.key), None),
            |name| {
                mode_action(name, binding.args.as_ref()).unwrap_or_else(|| {
                    plugin_action(name.clone(), binding.args.as_ref().and_then(to_toml))
                })
            },
        );
        let table = match &mode {
            Some(mode) => kb.modes.entry(mode.clone()).or_default(),
            None => &mut kb.global,
        };
        if let Some(existing) = table.get(&keys) {
            tracing::info!(
                keys,
                ?existing,
                "lua: config.toml binds this key; keeping its binding"
            );
            continue;
        }
        table.insert(keys.clone(), action);
        if let Err(error) = Resolver::new(kb) {
            let table = match &mode {
                Some(mode) => kb.modes.entry(mode.clone()).or_default(),
                None => &mut kb.global,
            };
            table.remove(&keys);
            tracing::warn!(keys, %error, "lua: binding rejected");
        }
    }
}

/// Start the worker for an attach over `socket` once a Lua file is known,
/// once per process. Lua reaches the server on `socket`; an
/// attach over SSH or QUIC leaves Lua without one.
pub(crate) fn start(socket: Option<&Path>) {
    // Called on every loop step: free unless a file waits.
    if !WANTED.swap(false, Ordering::Relaxed) {
        return;
    }
    let path = {
        let shared = shared();
        if shared.worker.is_some() {
            return;
        }
        shared.path.clone()
    };
    let Some(path) = path else {
        return;
    };
    let socket = socket.map(Path::to_path_buf);
    let connect: phux_lua::worker::Connect = Box::new(move || {
        let socket = socket.ok_or_else(|| {
            ApiError::new(
                "no_server",
                "Lua reaches a server only over a local socket attach",
            )
        })?;
        let host = phux_lua::PhuxHost::connect(&socket)?;
        Ok(std::rc::Rc::new(host) as std::rc::Rc<dyn phux_lua::Host>)
    });
    let worker = Worker::spawn(connect, Box::new(|| WAKE.notify_one()));
    if !worker.send(Job::Load(path)) {
        tracing::warn!("lua: the Lua thread did not start");
    }
    shared().worker = Some(worker);
}

/// Resolves when the worker queued something for [`drain`]; never without
/// a worker.
pub(crate) async fn woken() {
    WAKE.notified().await;
}

/// Everything the worker queued.
#[must_use]
pub(crate) fn drain() -> Vec<Request> {
    let shared = shared();
    let requests = shared
        .worker
        .as_ref()
        .map(|worker| std::iter::from_fn(|| worker.try_recv()).collect())
        .unwrap_or_default();
    drop(shared);
    requests
}

fn send(job: Job) -> bool {
    shared()
        .worker
        .as_ref()
        .is_some_and(|worker| worker.send(job))
}

/// Where a Lua action applies: the attached session and the focused pane,
/// in the ids `PhuxHost` uses.
#[must_use]
pub(crate) fn scope(
    origin: Origin,
    session_id: Option<String>,
    focused: Option<&phux_protocol::ResourceId>,
) -> Scope {
    let mut scope = Scope::new(origin);
    scope.session_id = session_id;
    scope.block_id = focused.map(phux_lua::block_id);
    scope
}

/// Wake the loop to take what the Lua thread asked for, or work this
/// client queued for it.
pub(crate) fn wake() {
    WAKE.notify_one();
}

/// Run a [`PLUGIN`] plugin-action: a Lua action, a key's functions, or a
/// question's answer. `false` when `plugin` is another plugin.
pub(crate) fn route(
    plugin: &str,
    id: &str,
    args: &BTreeMap<String, toml::Value>,
    scope: Scope,
) -> bool {
    if plugin != PLUGIN {
        return false;
    }
    let input = args.get("input").map(to_json);
    if let Some(n) = id.strip_prefix(ANSWER_PREFIX) {
        let text = args.get("text").and_then(toml::Value::as_str);
        let answer = match (text, input) {
            (Some(text), _) => Answer::Text(text.to_owned()),
            (None, Some(Value::String(id))) => Answer::Id(id),
            _ => Answer::none("cancelled"),
        };
        answer_question(n.parse().unwrap_or_default(), answer);
        return true;
    }
    if let Some(key) = id.strip_prefix(KEY_PREFIX) {
        if !send(Job::Press {
            key: key.to_owned(),
            scope,
            prefix: Vec::new(),
        }) {
            tracing::warn!(key, "lua: no worker for a key");
        }
        return true;
    }
    let args = match input {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    if !send(Job::Action {
        name: id.to_owned(),
        args,
        scope,
    }) {
        tracing::warn!(action = id, "lua: no worker for an action");
    }
    true
}

/// Whether `plugin`'s action `id` answers a question.
fn is_answer(plugin: &str, id: &str) -> bool {
    plugin == PLUGIN && id.starts_with(ANSWER_PREFIX)
}

/// Keep `reply` for an overlay's answer; the number goes in `answer:<n>`.
pub(crate) fn ask(reply: Sender<Answer>) -> u64 {
    let n = NEXT_QUESTION.fetch_add(1, Ordering::Relaxed);
    questions().insert(n, reply);
    n
}

fn answer_question(n: u64, answer: Answer) {
    let reply = questions().remove(&n);
    if let Some(reply) = reply {
        let _ = reply.send(answer);
    }
}

/// The commit of a question's row or field.
#[must_use]
pub(crate) fn answer_action(n: u64, input: Option<String>) -> ResolvedAction {
    let mut args = BTreeMap::from([
        ("plugin".to_owned(), toml::Value::String(PLUGIN.to_owned())),
        (
            "id".to_owned(),
            toml::Value::String(format!("{ANSWER_PREFIX}{n}")),
        ),
    ]);
    if let Some(input) = input {
        args.insert("input".to_owned(), toml::Value::String(input));
    }
    crate::attach::resolved(PLUGIN_ACTION_NAME, args)
}

/// The fixed args a text field commits with, besides `text`.
#[must_use]
pub(crate) fn answer_args(n: u64) -> BTreeMap<String, toml::Value> {
    answer_action(n, None).args
}

/// An overlay asking a Lua question: dismissed unanswered, it answers
/// `cancelled`. Answered after Lua stopped waiting, the answer is dropped.
pub(crate) struct Asking {
    inner: Box<dyn crate::render::overlay::RenderOverlay>,
    question: u64,
    until: std::time::Instant,
}

impl Asking {
    pub(crate) fn new(
        inner: Box<dyn crate::render::overlay::RenderOverlay>,
        question: u64,
        until: std::time::Instant,
    ) -> Self {
        Self {
            inner,
            question,
            until,
        }
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        answer_question(self.question, Answer::none("cancelled"));
    }
}

mod overlay;

#[cfg(test)]
mod tests;

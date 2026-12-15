//! Rex-compatible Lua in the terminal client (`docs/lua.md`).
//!
//! The file `[lua] init` names is read twice: here, without a server, for
//! the keymap and the palette; and on a [`phux_lua::worker::Worker`] thread, against the
//! server, to run its actions. Lua actions ride the plugin-action path under
//! the plugin id [`PLUGIN`], so palette rows, which-key, and key merging
//! work as they do for manifest plugins. What only this client can do (focus,
//! zoom, a floating pane, a question) comes back as a [`phux_lua::worker::Request`] the attach
//! loop answers.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, PoisonError};

use phux_config::keybind::{ResolvedAction, Resolver, is_valid_mode_name, parse_chord_sequence};
use phux_config::plugin::actions::{PluginActionEntry, plugin_action};
use phux_config::{Action, Config, KeybindingsCfg, ParamAction};
use phux_lua::worker::{Job, Loaded};
mod owner;
pub(crate) use owner::Owner;
use phux_lua::{Answer, Origin, Scope};
use serde_json::Value;

/// The plugin id Lua actions run under.
pub(crate) const PLUGIN: &str = "lua";

/// An action id that runs a key's Lua functions: `key:<key>`. Lua action
/// names are `[a-z0-9_]+`, so no action can collide.
const KEY_PREFIX: &str = "key:";

/// An action id that answers a question: `answer:<n>`.
const ANSWER_PREFIX: &str = "answer:";

/// Questions waiting for an answer, by the number in `answer:<n>`.
static QUESTIONS: Mutex<BTreeMap<u64, Sender<Answer>>> = Mutex::new(BTreeMap::new());

static NEXT_QUESTION: AtomicU64 = AtomicU64::new(1);

fn questions() -> MutexGuard<'static, BTreeMap<u64, Sender<Answer>>> {
    QUESTIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Read the accepted config's compatibility script for keys and palette rows.
/// The runtime worker belongs to its attach, never to this process-wide reader.
#[must_use]
pub(crate) fn snapshot_at(cfg: &Config, config: &Path) -> Option<Loaded> {
    let path = cfg
        .lua
        .init_path(config.parent().unwrap_or_else(|| Path::new("")))?;
    let loaded = phux_lua::worker::inspect_for_report(&path, true);
    if let Some(error) = &loaded.error {
        tracing::warn!(file = %path.display(), %error, "lua: the file stopped with an error");
    }
    for diagnostic in &loaded.diagnostics {
        tracing::warn!(file = %path.display(), "lua: {diagnostic}");
    }
    Some(loaded)
}

pub(crate) fn load_errors(loaded: &Loaded) -> impl Iterator<Item = String> {
    loaded.error.iter().cloned().chain(
        loaded
            .diagnostics
            .iter()
            .filter(|d| d.level == phux_lua::Level::Error)
            .map(ToString::to_string),
    )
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

fn lua_action(id: String, input: Option<toml::Value>) -> ParamAction {
    let mut action = plugin_action(PLUGIN.to_owned(), id);
    if let Some(input) = input {
        action.args.insert("input".to_owned(), input);
    }
    action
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
            .map_or_default(|cfg| cfg.keybindings);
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
    // A mode can be entered before its first binding is visited.
    for mode in loaded.modes.iter().filter(|m| is_valid_mode_name(&m.name)) {
        kb.modes.entry(mode.name.clone()).or_default();
        kb.mode_options
            .entry(mode.name.clone())
            .or_insert(phux_config::ModeOptions {
                exclusive: mode.exclusive,
            });
    }
    unbind_defaults(kb, loaded);
    // Validate a clean keymap once. On conflict, replay newest first so
    // only the offending bindings are dropped.
    if loaded.bindings.len() > 1 {
        let mut candidate = kb.clone();
        apply_bindings(&mut candidate, loaded, false);
        if Resolver::new(&candidate).is_ok() {
            *kb = candidate;
            return;
        }
    }
    apply_bindings(kb, loaded, true);
}

fn apply_bindings(kb: &mut KeybindingsCfg, loaded: &Loaded, validate_each: bool) {
    let mut claimed = kb.unbound_direct.clone();
    for binding in loaded.bindings.iter().rev() {
        let keys = binding.key.to_phux();
        let mode = &binding.key.mode;
        let Some(table) = binding_table(kb, mode.as_deref()) else {
            tracing::warn!(?mode, "lua: invalid key mode");
            continue;
        };
        let sequence = match parse_chord_sequence(&keys) {
            Ok(sequence) => sequence,
            Err(error) => {
                tracing::warn!(keys, %error, "lua: binding rejected");
                continue;
            }
        };
        if !claimed.insert((mode.clone(), sequence)) {
            continue;
        }
        if let Some(existing) = table.get(&keys) {
            tracing::info!(
                keys,
                ?existing,
                "lua: config.toml binds this key; keeping its binding"
            );
            continue;
        }
        table.insert(keys.clone(), binding_action(binding));
        if validate_each && let Err(error) = Resolver::new(kb) {
            if let Some(table) = binding_table(kb, mode.as_deref()) {
                table.remove(&keys);
            }
            tracing::warn!(keys, %error, "lua: binding rejected");
        }
    }
}

fn binding_table<'a>(
    kb: &'a mut KeybindingsCfg,
    mode: Option<&str>,
) -> Option<&'a mut BTreeMap<String, Action>> {
    match mode {
        Some(mode) => kb.modes.get_mut(mode),
        None => Some(&mut kb.global),
    }
}

fn binding_action(binding: &phux_lua::BindingInfo) -> Action {
    let Some(name) = &binding.action else {
        return Action::Parameterized(lua_action(format!("{KEY_PREFIX}{}", binding.key), None));
    };
    mode_action(name, binding.args.as_ref()).unwrap_or_else(|| {
        Action::Parameterized(lua_action(
            name.clone(),
            binding.args.as_ref().and_then(to_toml),
        ))
    })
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

/// Run a [`PLUGIN`] plugin-action: a Lua action, a key's functions, or a
/// question's answer. `false` when `plugin` is another plugin.
pub(crate) fn route(
    plugin: &str,
    id: &str,
    args: &BTreeMap<String, toml::Value>,
    scope: Scope,
) -> bool {
    route_owned(None, plugin, id, args, scope)
}

pub(crate) fn route_owned(
    owner: Option<&Owner>,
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
        if !owner.is_some_and(|owner| {
            owner.send(Job::Press {
                key: key.to_owned(),
                scope,
                prefix: Vec::new(),
            })
        }) {
            tracing::warn!(key, "lua: no worker for a key");
        }
        return true;
    }
    let args = match input {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    if !owner.is_some_and(|owner| {
        owner.send(Job::Action {
            name: id.to_owned(),
            args,
            scope,
        })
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
    let ParamAction { action, args } = lua_action(
        format!("{ANSWER_PREFIX}{n}"),
        input.map(toml::Value::String),
    );
    ResolvedAction { action, args }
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
    owner: Option<std::sync::Arc<AtomicBool>>,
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
            owner: None,
        }
    }

    pub(crate) fn with_owner(mut self, owner: std::sync::Arc<AtomicBool>) -> Self {
        self.owner = Some(owner);
        self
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

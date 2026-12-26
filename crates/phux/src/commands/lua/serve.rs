//! `phux lua serve`: the person's Lua for a client that cannot run it itself,
//! as the Blood ones. It runs this between two pipes, one for each computer
//! it shows.
//!
//! One JSON object with one key each line. In: `load`, `run`, `press`, and
//! `did` and `answer` for what was asked of the client. Out: `loaded` for each
//! `load`, `done` for each `run` and `press`, `do` for what only a client can
//! do, `ask` for a question to the person, and `log`. A file with a mistake
//! leaves what the last good one declared at work. It ends with its input.

use std::collections::{HashMap, VecDeque};
use std::io::BufRead as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Sender};

use phux_lua::client::{ClientOp, Direction, Float};
use phux_lua::worker::{Job, Loaded, Request, Worker};
use phux_lua::{Answer, ApiError, Args, Origin, Prompt, PromptText, Scope};
use serde::Deserialize;
use serde_json::{Value, json};

#[cfg(unix)]
mod far;
mod keymap;

/// What the loop waits for.
enum Turn {
    Line(String),
    Look,
    End,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Said {
    Load {},
    Run {
        /// Its `done` has it too.
        #[serde(default)]
        id: u64,
        name: String,
        pane: Option<String>,
        session: Option<String>,
    },
    Press {
        #[serde(default)]
        id: u64,
        key: String,
        pane: Option<String>,
        session: Option<String>,
    },
    /// `pane` is the one that a `float` opened.
    Did {
        id: u64,
        pane: Option<String>,
        error: Option<String>,
    },
    /// Neither: the person closed the question.
    Answer {
        id: u64,
        picked: Option<Vec<String>>,
        text: Option<String>,
    },
}

/// What the Lua thread waits for.
enum Waiting {
    /// With what an error of it is called.
    Op(&'static str, Sender<Result<Value, ApiError>>),
    Question(Prompt, Sender<Answer>),
}

struct Serving {
    worker: Worker,
    /// The last file without a mistake that stops it.
    loaded: Option<Box<Loaded>>,
    /// How often the file is still to be read, and what was said meanwhile.
    loading: u32,
    held: VecDeque<Said>,
    /// What runs, and what comes after it: the Lua thread does one at a time.
    running: VecDeque<u64>,
    waiting: HashMap<u64, Waiting>,
    asked: u64,
}

pub(super) fn run(host: Option<&str>, socket: Option<PathBuf>) -> ExitCode {
    let (turns, turn) = mpsc::channel();
    let Some(socket) = socket.or_else(phux_lua::default_socket) else {
        error!("no phux server socket");
        return ExitCode::FAILURE;
    };
    #[cfg(unix)]
    let door = |host| far::door(host, phux_config::socket::is_line_two(&socket));
    #[cfg(unix)]
    let door = match host.map(door).transpose() {
        Ok(door) => door,
        Err(why) => {
            error!("a socket for the other computer: {why}");
            return ExitCode::FAILURE;
        }
    };
    #[cfg(unix)]
    let socket = door.as_ref().map_or(socket, far::Door::socket);
    #[cfg(not(unix))]
    if host.is_some() {
        error!("--host needs Unix sockets");
        return ExitCode::FAILURE;
    }
    let look = turns.clone();
    let worker = Worker::spawn(
        Box::new(move || super::server(&socket)),
        Box::new(move || {
            let _ = look.send(Turn::Look);
        }),
    );
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if turns.send(Turn::Line(line)).is_err() {
                return;
            }
        }
        let _ = turns.send(Turn::End);
    });
    let mut serving = Serving {
        worker,
        loaded: None,
        loading: 0,
        held: VecDeque::new(),
        running: VecDeque::new(),
        waiting: HashMap::new(),
        asked: 0,
    };
    while let Ok(turn) = turn.recv() {
        match turn {
            Turn::Line(line) => match serde_json::from_str(&line) {
                Ok(said) => serving.hear(said),
                Err(why) => tracing::warn!(%why, "not a line of lua serve"),
            },
            Turn::Look => {
                while let Some(request) = serving.worker.try_recv() {
                    serving.pass_on(request);
                }
            }
            Turn::End => break,
        }
    }
    // The Lua thread may be in the middle of something; it ends with the process.
    ExitCode::SUCCESS
}

fn done(id: u64, name: &str, why: Option<&str>) {
    say(&json!({ "done": { "id": id, "name": name, "why": why } }));
}

fn say(line: &Value) {
    outln!("{line}");
}

fn scope(origin: Origin, pane: Option<&str>, session: Option<String>) -> Scope {
    let mut scope = Scope::new(origin);
    scope.block_id = pane
        .and_then(|pane| phux_lua::parse_block(pane).ok())
        .map(|pane| phux_lua::block_id(&pane));
    scope.session_id = session.map(|key| format!("session:{key}"));
    scope
}

/// A pane as phux writes it: `@7`, `box/@7`.
fn pane(block: &str) -> String {
    let id = block.strip_prefix("block:").unwrap_or(block);
    if id.contains('@') {
        id.to_owned()
    } else {
        format!("@{id}")
    }
}

impl Serving {
    fn hear(&mut self, said: Said) {
        // A key means what the file that is being read says.
        if self.loading > 0 && matches!(said, Said::Run { .. } | Said::Press { .. }) {
            return self.held.push_back(said);
        }
        let job = match said {
            Said::Load {} => match super::config_file(None, None) {
                Ok(path) => {
                    self.loading += 1;
                    Job::Load(path)
                }
                Err(why) if why.code == "not_found" => {
                    self.loaded = None;
                    return say(&json!({ "loaded": { "path": "" } }));
                }
                Err(why) => return say(&json!({ "loaded": { "path": "", "error": why.message } })),
            },
            Said::Run {
                id,
                name,
                pane,
                session,
            } => {
                self.running.push_back(id);
                Job::Action {
                    name,
                    args: Args::new(),
                    scope: scope(Origin::Palette, pane.as_deref(), session),
                }
            }
            Said::Press {
                id,
                key,
                pane,
                session,
            } => {
                let scope = scope(Origin::Key, pane.as_deref(), session);
                let Some(job) = self.press(&key, scope) else {
                    return done(id, &key, Some("the file no longer binds this key"));
                };
                self.running.push_back(id);
                job
            }
            Said::Did { id, pane, error } => return self.did(id, pane, error),
            Said::Answer { id, picked, text } => return self.answer(id, picked, text),
        };
        if !self.worker.send(job) {
            done(0, "Lua", Some("it has stopped"));
        }
    }

    /// What the newest binding of a key runs. A key in a mode is `mode/key`.
    fn press(&self, key: &str, scope: Scope) -> Option<Job> {
        let bound = self
            .loaded
            .as_ref()?
            .bindings
            .iter()
            .rev()
            .find(|b| b.key.to_string() == key)?;
        Some(match &bound.action {
            Some(name) => Job::Action {
                name: name.clone(),
                args: bound
                    .args
                    .as_ref()
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
                scope,
            },
            None => Job::Press {
                key: bound.key.to_string(),
                scope,
                prefix: Vec::new(),
            },
        })
    }

    fn did(&mut self, id: u64, pane: Option<String>, error: Option<String>) {
        let Some(Waiting::Op(code, reply)) = self.waiting.remove(&id) else {
            return;
        };
        let _ = reply.send(
            match (
                error,
                pane.and_then(|pane| phux_lua::parse_block(&pane).ok()),
            ) {
                (Some(why), _) => Err(ApiError::new(code, why)),
                (None, Some(pane)) => {
                    let block = phux_lua::block_id(&pane);
                    Ok(json!({ "layer_id": format!("{LAYER}{block}"), "block_ids": [block] }))
                }
                (None, None) => Ok(Value::Null),
            },
        );
    }

    fn answer(&mut self, id: u64, picked: Option<Vec<String>>, text: Option<String>) {
        let Some(Waiting::Question(prompt, reply)) = self.waiting.remove(&id) else {
            return;
        };
        let _ = reply
            .send(answered(&prompt, picked, text).unwrap_or_else(|| Answer::none("cancelled")));
    }

    fn wait_for(&mut self, what: Waiting) -> u64 {
        self.asked += 1;
        self.waiting.insert(self.asked, what);
        self.asked
    }

    fn pass_on(&mut self, request: Request) {
        match request {
            Request::Loaded(loaded) => {
                say(&json!({ "loaded": told(&loaded) }));
                if loaded.error.is_none() || self.loaded.is_none() {
                    self.loaded = Some(loaded);
                }
                self.loading = self.loading.saturating_sub(1);
                if self.loading == 0 {
                    for said in std::mem::take(&mut self.held) {
                        self.hear(said);
                    }
                }
            }
            Request::Client { op, scope, reply } => match wish(&op) {
                Ok(mut wish) => {
                    wish["id"] = self.wait_for(Waiting::Op(code(&op), reply)).into();
                    wish["on"] = scope.block_id.as_deref().map(pane).into();
                    say(&json!({ "do": wish }));
                }
                Err(why) => {
                    let _ = reply.send(Err(why));
                }
            },
            Request::Prompt { prompt, reply, .. } => {
                let mut ask = question(&prompt);
                ask["id"] = self.wait_for(Waiting::Question(prompt, reply)).into();
                say(&json!({ "ask": ask }));
            }
            Request::Log(level, text) => {
                say(&json!({ "log": { "level": level.as_str(), "text": text } }));
            }
            Request::Done { name, result } => {
                let id = self.running.pop_front().unwrap_or_default();
                done(id, &name, result.err().as_deref());
            }
        }
    }
}

/// What names a thing that is not there says so.
const fn code(op: &ClientOp) -> &'static str {
    match op {
        ClientOp::FocusBlock(_)
        | ClientOp::FocusWindow(_)
        | ClientOp::GotoTab(_)
        | ClientOp::SelectSession { .. }
        | ClientOp::CloseLayer(_) => "not_found",
        _ => "failed",
    }
}

/// The id of a floating layer is that of its pane.
const LAYER: &str = "layer:float/";

/// One chord and no mode, which is all that the desktop app has.
const fn single(key: &phux_lua::keys::KeySpec) -> bool {
    key.mode.is_none() && key.chords.len() == 1
}

fn told(loaded: &Loaded) -> Value {
    let actions: Vec<Value> = loaded
        .actions
        .iter()
        .map(|a| json!({ "name": a.name, "title": a.title }))
        .collect();
    let mut keys: Vec<(String, Option<&String>)> = Vec::new();
    for bound in loaded.bindings.iter().filter(|b| single(&b.key)) {
        // One with arguments, or a function, is no action of its own.
        let runs = bound.action.as_ref().filter(|_| bound.args.is_none());
        // The newest binding of a key is the one that counts.
        keys.retain(|(key, _)| *key != bound.key.key());
        keys.push((bound.key.key(), runs));
    }
    let keys: Vec<Value> = keys
        .into_iter()
        .map(|(key, runs)| json!({ "key": key, "runs": runs }))
        .collect();
    let unbound: Vec<String> = loaded
        .unbound
        .iter()
        .filter(|key| single(key))
        .map(phux_lua::keys::KeySpec::key)
        .collect();
    let notes: Vec<String> = loaded.diagnostics.iter().map(ToString::to_string).collect();
    json!({ "path": loaded.path, "actions": actions, "keys": keys, "unbound": unbound, "keymap": keymap::layer(loaded), "notes": notes, "error": loaded.error })
}

const fn side(to: Direction) -> &'static str {
    match to {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}

fn float(float: &Float) -> Value {
    let mut env = float.env.clone();
    if let Some(dir) = phux_lua::shim::install()
        && !env
            .iter()
            .any(|(name, _)| name == phux_lua::shim::REX_BIN_DIR)
    {
        env.push((
            phux_lua::shim::REX_BIN_DIR.to_owned(),
            dir.to_string_lossy().into_owned(),
        ));
    }
    json!({ "op": "float", "argv": float.command, "cwd": float.cwd, "env": env, "label": float.label, "type": float.initial_input })
}

/// What the client is to do.
fn wish(op: &ClientOp) -> Result<Value, ApiError> {
    let plain = |name: &str| json!({ "op": name });
    let to = |name: &str, d: Direction| json!({ "op": name, "to": side(d) });
    Ok(match op {
        ClientOp::Split(d) => to("split", *d),
        ClientOp::Focus(d) => to("focus", *d),
        ClientOp::Move(d) => to("move", *d),
        ClientOp::Resize { direction, amount } => {
            json!({ "op": "resize", "to": side(*direction), "cells": amount })
        }
        ClientOp::FocusNext => plain("next-pane"),
        ClientOp::FocusPrevious => plain("previous-pane"),
        ClientOp::FocusBlock(block) => {
            json!({ "op": "focus-pane", "pane": phux_lua::parse_block(block).map(|id| pane(&phux_lua::block_id(&id)))? })
        }
        ClientOp::Zoom(want) => json!({ "op": "zoom", "want": want }),
        ClientOp::ClosePane => plain("close-pane"),
        ClientOp::NewTab => plain("new-tab"),
        ClientOp::CloseTab => plain("close-tab"),
        ClientOp::NextTab => plain("next-tab"),
        ClientOp::PreviousTab => plain("previous-tab"),
        ClientOp::GotoTab(n) => json!({ "op": "tab", "n": n }),
        ClientOp::FocusWindow(window) => {
            let (_, tab) = window
                .rsplit_once('/')
                .ok_or_else(|| ApiError::bad_request(format!("{window} is not a window id")))?;
            json!({ "op": "show-tab", "tab": tab })
        }
        ClientOp::RenameTab => plain("rename-tab"),
        ClientOp::NewSession => plain("new-session"),
        ClientOp::NextSession => plain("next-session"),
        ClientOp::PreviousSession => plain("previous-session"),
        ClientOp::Palette => plain("find"),
        // One finder has both in the desktop app.
        ClientOp::SwitchSession => json!({ "op": "find", "to": "sessions" }),
        ClientOp::SelectSession { session_id, .. } => {
            json!({ "op": "show-session", "session": session_id.strip_prefix("session:").unwrap_or(session_id) })
        }
        ClientOp::Float(spec) | ClientOp::NewLayer(spec) => float(spec),
        ClientOp::CloseLayer(id) => {
            let block = id
                .strip_prefix(LAYER)
                .ok_or_else(|| ApiError::not_found(format!("no floating layer {id}")))?;
            json!({ "op": "close-float", "pane": pane(block) })
        }
        // The Lua thread does these itself.
        ClientOp::RenamePane | ClientOp::SendKey(_) | ClientOp::OpenUrl(_) => {
            return Err(ApiError::unsupported(&format!("{op:?}")));
        }
        ClientOp::Other { name, .. } => return Err(ApiError::unsupported(name)),
    })
}

fn question(prompt: &Prompt) -> Value {
    let mut ask = json!({});
    if let Prompt::Pick {
        items,
        multiple,
        allow_other,
        ..
    } = prompt
    {
        ask["items"] = items
            .iter()
            .map(|item| json!({ "id": item.id, "label": item.title, "detail": item.detail.as_ref().or(item.subtitle.as_ref()), "ticked": item.selected }))
            .collect();
        ask["several"] = (*multiple).into();
        ask["other"] = (*allow_other).into();
    }
    let (Prompt::Input(text) | Prompt::Pick { text, .. }) = prompt;
    let PromptText {
        title,
        placeholder,
        value,
        confirm,
        timeout,
    } = text;
    ask["title"] = title.as_str().into();
    ask["hint"] = json!(placeholder);
    ask["text"] = json!(value);
    ask["confirm"] = json!(confirm);
    ask["seconds"] = (*timeout).into();
    ask
}

/// The answer in the kind that the question wants, or nothing.
fn answered(prompt: &Prompt, picked: Option<Vec<String>>, text: Option<String>) -> Option<Answer> {
    match prompt {
        Prompt::Input(_) => text.map(Answer::Text),
        Prompt::Pick { multiple: true, .. } => picked.map(Answer::Ids),
        Prompt::Pick { allow_other, .. } => picked
            .and_then(|ids| ids.into_iter().next())
            .map(Answer::Id)
            .or_else(|| text.filter(|_| *allow_other).map(Answer::Other)),
    }
}

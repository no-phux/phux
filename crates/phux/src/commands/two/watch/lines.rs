//! What a change means in the words that `phux watch` prints.

use std::collections::{BTreeMap, BTreeSet};

use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::terminal::{Commands, Detail};
use phux_protocol::v2::{
    self as wire, Activity, AskId, BlockKey, BlockView, Change, Outcome, SessionKey, SessionView,
    terminal,
};
use serde::Deserialize as _;
use serde_json::{Value, json};

use crate::output::quoted;

/// What is told of a block.
pub(super) const OF_BLOCK: &[&str] = &[
    "asked",
    terminal::BELL,
    terminal::COMMAND_FINISHED,
    terminal::COMMAND_STARTED,
    "cwd_changed",
    "done",
    "exited",
    "idle",
    "killed",
    "needs_you",
    terminal::NOTIFY,
    "pane_closed",
    "pane_spawned",
    "title_changed",
    "working",
];
/// What is told of a session, to who watches all of them.
pub(super) const OF_SESSION: &[&str] = &["session_created", "session_deleted", "session_renamed"];

pub(super) struct Line {
    pub(super) word: String,
    human: String,
    pub(super) json: Value,
}

impl Line {
    /// `of` names what it is about, as `terminal` or `session`.
    fn new(of: (&str, &str), word: &str, human: &str, fields: Value) -> Self {
        let mut json = fields;
        if !json.is_object() {
            json = json!({});
        }
        json["event"] = word.into();
        json[of.0] = of.1.into();
        Self {
            word: word.to_owned(),
            human: format!("{}\t{word}{human}", of.1),
            json,
        }
    }

    fn block(at: &str, word: &str) -> Self {
        Self::new(("terminal", at), word, "", json!({}))
    }

    fn exit(at: &str, word: &str, code: Option<i32>) -> Self {
        let fields = json!({ "exit_code": code });
        Self::new(("terminal", at), word, &exit_suffix(code), fields)
    }

    pub(super) fn print(&self, json: bool) {
        if json {
            outln!("{}", self.json);
        } else {
            outln!("{}", self.human);
        }
    }
}

/// What was already true, so that a later change is told apart from it.
#[derive(Default)]
pub(super) struct Known {
    /// Told of nothing but this block.
    only: Option<BlockKey>,
    blocks: BTreeMap<BlockKey, Had>,
    sessions: BTreeMap<SessionKey, String>,
}

#[derive(Default)]
struct Had {
    at: String,
    session: Option<SessionKey>,
    activity: Option<&'static str>,
    title: Option<String>,
    directory: Option<String>,
    outcome: Option<&'static str>,
    /// The questions that are open.
    asks: Vec<(AskId, u64)>,
    /// How many commands of its shell are over.
    commands: u64,
}

impl Had {
    /// What an event may not have told: a command that ended while nobody
    /// listened.
    fn finished(&mut self, status: &wire::Status) -> Option<Line> {
        let commands = commands_of(status)?;
        let had = std::mem::replace(&mut self.commands, commands.over);
        let code = commands.last.exit_code;
        (commands.over > had).then(|| Line::exit(&self.at, terminal::COMMAND_FINISHED, code))
    }

    /// Those that are new among all that are open.
    fn asked(&mut self, asks: &[wire::Ask]) -> Vec<Line> {
        let had = std::mem::replace(&mut self.asks, asks.iter().map(name_of).collect());
        let new = asks.iter().filter(|ask| !had.contains(&name_of(ask)));
        new.map(|ask| asked(&self.at, ask)).collect()
    }
}

fn name_of(ask: &wire::Ask) -> (AskId, u64) {
    (ask.id.clone(), ask.revision)
}

fn commands_of(status: &wire::Status) -> Option<Commands> {
    Detail::deserialize(status.detail.as_ref()?).ok()?.commands
}

impl Known {
    pub(super) fn new(only: Option<BlockKey>) -> Self {
        Self {
            only,
            ..Self::default()
        }
    }

    /// Let go of the sessions that are not there any more.
    pub(super) fn keep(&mut self, there: &BTreeSet<SessionKey>) -> Vec<Line> {
        let had: BTreeSet<_> = self.sessions.keys().copied().collect();
        let gone = had.difference(there);
        gone.flat_map(|key| self.session_gone(*key)).collect()
    }

    pub(super) fn session_gone(&mut self, key: SessionKey) -> Vec<Line> {
        let mut lines = self.closed(key, None);
        let name = self.sessions.remove(&key);
        lines.extend(name.map(|name| of_session(key, "session_deleted", &name)));
        lines
    }

    /// The blocks of a session that a reading does not have any more.
    fn closed(&mut self, session: SessionKey, now: Option<&SessionView>) -> Vec<Line> {
        let has = |key: &BlockKey| {
            let mut there = now.iter().flat_map(|now| &now.blocks);
            there.any(|one| one.block.key == *key)
        };
        let is_gone = |key: &BlockKey, had: &mut Had| had.session == Some(session) && !has(key);
        let gone = self.blocks.extract_if(.., is_gone);
        let end = |key| {
            let mut left = now.iter().flat_map(|now| now.left.iter().rev());
            left_with(left.find(|left| left.block == key)?.why.known())
        };
        gone.flat_map(|(key, had)| ended(&had, end(key))).collect()
    }

    /// What a reading of a session has that was not known, and the other way
    /// round. Nobody is told of the first one.
    pub(super) fn read(&mut self, now: &SessionView) -> Vec<Line> {
        let mut lines = self.closed(now.session.key, Some(now));
        lines.extend(self.session(&now.session));
        for one in &now.blocks {
            lines.extend(self.viewed(one));
        }
        lines
    }

    fn viewed(&mut self, one: &BlockView) -> Vec<Line> {
        let key = one.block.key;
        let is_new = !self.blocks.contains_key(&key);
        let mut lines = self.block(&one.block);
        let Some(had) = self.blocks.get_mut(&key) else {
            return lines;
        };
        if is_new {
            // They ended before anybody here knew of it.
            let commands = one.status.as_deref().and_then(commands_of);
            had.commands = commands.map_or(0, |commands| commands.over);
        }
        lines.extend(had.asked(&one.asks));
        if let Some(status) = &one.status {
            lines.extend(self.status(key, status));
        }
        lines
    }

    pub(super) fn hear(&mut self, event: &EventSent) -> Vec<Line> {
        let Some(change) = event.event.change.known() else {
            return Vec::new();
        };
        match change {
            Change::Session(session) => self.session(session).into_iter().collect(),
            Change::SessionGone => event.session.map_or_default(|key| self.session_gone(key)),
            Change::Block(block) => self.block(block),
            // It comes to another session as it was.
            Change::BlockGone { left, .. } if is_moved(left.as_deref()) => Vec::new(),
            Change::BlockGone { block, left } => {
                let had = self.blocks.remove(block);
                let end = left.as_deref().and_then(|left| left_with(left.why.known()));
                had.map_or_default(|had| ended(&had, end))
            }
            Change::Status { block, status } => self.status(*block, status),
            Change::Ask { block, ask } => {
                let had = self.blocks.get_mut(block);
                had.map(|had| {
                    had.asks.push(name_of(ask));
                    asked(&had.at, ask)
                })
                .into_iter()
                .collect()
            }
            Change::Custom { block, name } => {
                let had = self.blocks.get_mut(block);
                had.map(|had| {
                    had.commands += u64::from(name == terminal::COMMAND_FINISHED);
                    own(&had.at, name, event.body.as_ref())
                })
                .into_iter()
                .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The session that the one block goes on in.
    pub(super) fn moved_to(&self, event: &EventSent) -> Option<SessionKey> {
        let Some(Change::BlockGone { block, left }) = event.event.change.known() else {
            return None;
        };
        let Some(wire::LeftWhy::Moved { to }) = left.as_deref()?.why.known() else {
            return None;
        };
        to.filter(|_| self.only == Some(*block))
    }

    fn session(&mut self, session: &wire::Session) -> Option<Line> {
        if self.only.is_some() {
            return None;
        }
        let had = self.sessions.insert(session.key, session.name.clone());
        let word = match had {
            None => "session_created",
            Some(had) if had != session.name => "session_renamed",
            Some(_) => return None,
        };
        Some(of_session(session.key, word, &session.name))
    }

    fn block(&mut self, block: &wire::Block) -> Vec<Line> {
        let mut lines = Vec::new();
        if self.only.is_some_and(|only| only != block.key) {
            return lines;
        }
        let had = self.blocks.entry(block.key).or_insert_with(|| {
            let at = format!("@{}", block.alias.0);
            lines.push(Line::block(&at, "pane_spawned"));
            Had {
                at,
                ..Had::default()
            }
        });
        had.session = Some(block.session);
        let outcome = block.run.as_ref().and_then(|run| run.outcome.as_ref());
        let over = outcome.and_then(wire::Open::known).and_then(over);
        let word = over.map(|(word, _)| word);
        if word != had.outcome {
            had.outcome = word;
            lines.extend(over.map(|(word, code)| Line::exit(&had.at, word, code)));
        }
        lines
    }

    fn status(&mut self, block: BlockKey, status: &wire::Status) -> Vec<Line> {
        let mut lines = Vec::new();
        let Some(had) = self.blocks.get_mut(&block) else {
            return lines;
        };
        lines.extend(had.finished(status));
        let activity = status.activity.known().copied().and_then(activity);
        if activity.is_some() && activity != had.activity {
            had.activity = activity;
            lines.extend(activity.map(|word| Line::block(&had.at, word)));
        }
        if status.title != had.title {
            had.title.clone_from(&status.title);
            lines.extend(status.title.as_ref().map(|title| {
                let human = format!(" {}", quoted(title));
                let fields = json!({ "title": title });
                Line::new(("terminal", &had.at), "title_changed", &human, fields)
            }));
        }
        if status.directory != had.directory {
            had.directory.clone_from(&status.directory);
            lines.extend(status.directory.as_ref().map(|cwd| {
                let fields = json!({ "cwd": cwd });
                Line::new(
                    ("terminal", &had.at),
                    "cwd_changed",
                    &format!(" {cwd}"),
                    fields,
                )
            }));
        }
        lines
    }
}

/// As 1.x writes it, where the other endings say `exit_code`.
fn pane_closed(at: &str, code: Option<i32>) -> Line {
    let fields = json!({ "exit_status": code });
    Line::new(("terminal", at), "pane_closed", &exit_suffix(code), fields)
}

fn of_session(key: SessionKey, word: &str, name: &str) -> Line {
    let fields = json!({ "name": name });
    let human = format!(" {}", quoted(name));
    Line::new(("session", &key.to_string()), word, &human, fields)
}

fn asked(at: &str, ask: &wire::Ask) -> Line {
    let suggestions = match ask.form.known() {
        Some(wire::AskForm::Choice { options, .. }) => {
            options.iter().map(|option| option.label.clone()).collect()
        }
        _ => Vec::new(),
    };
    let fields = json!({
        "id": ask.id.as_str(),
        "question": ask.title,
        "suggestions": suggestions,
    });
    let human = format!(" {}", quoted(&ask.title));
    Line::new(("terminal", at), "asked", &human, fields)
}

/// An event that a creator declared, with what its body says if that is JSON.
fn own(at: &str, name: &str, body: Option<&wire::Opaque>) -> Line {
    let body = body.and_then(|body| serde_json::from_slice::<Value>(&body.bytes).ok());
    let fields = body.unwrap_or_default();
    let code = fields["exit_code"].as_i64();
    let text = fields["title"].as_str().map(quoted);
    let human = match (code, text) {
        (Some(code), _) => format!(" exit={code}"),
        (None, Some(text)) => format!(" {text}"),
        (None, None) => String::new(),
    };
    Line::new(("terminal", at), name, &human, fields)
}

const fn over(outcome: &Outcome) -> Option<(&'static str, Option<i32>)> {
    match outcome {
        Outcome::Exited { code } => Some(("exited", Some(*code))),
        Outcome::Signaled { .. } => Some(("killed", None)),
        _ => None,
    }
}

fn is_moved(left: Option<&wire::Kept<wire::Left>>) -> bool {
    let why = left.and_then(|left| left.why.known());
    matches!(why, Some(wire::LeftWhy::Moved { .. }))
}

/// A block that goes with its program is told of once by the server, and here
/// twice as on 1.x: the program is over, and the pane is closed.
fn ended(had: &Had, end: Option<(&'static str, Option<i32>)>) -> Vec<Line> {
    let untold = end.filter(|_| had.outcome.is_none());
    let over = untold.map(|(word, code)| Line::exit(&had.at, word, code));
    let code = end.and_then(|(_, code)| code);
    over.into_iter()
        .chain([pane_closed(&had.at, code)])
        .collect()
}

fn left_with(why: Option<&wire::LeftWhy>) -> Option<(&'static str, Option<i32>)> {
    let wire::LeftWhy::Ended { outcome } = why? else {
        return None;
    };
    over(outcome.known()?)
}

const fn activity(activity: Activity) -> Option<&'static str> {
    match activity {
        Activity::Idle => Some("idle"),
        Activity::Working => Some("working"),
        Activity::NeedsYou => Some("needs_you"),
        Activity::Done => Some("done"),
        Activity::Unknown => None,
    }
}

fn exit_suffix(code: Option<i32>) -> String {
    code.map_or_else(String::new, |code| format!(" exit={code}"))
}

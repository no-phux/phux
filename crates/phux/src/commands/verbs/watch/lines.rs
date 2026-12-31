//! What a change means in the words that `phux watch` prints.

use std::collections::{BTreeMap, BTreeSet};

use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::terminal::{Commands, Detail};
use phux_protocol::v2::{
    self as wire, Activity, AskId, BlockKey, BlockView, Change, Outcome, RunId, SessionKey,
    SessionView, terminal,
};
use serde::Deserialize as _;
use serde_json::{Value, json};

use crate::commands::verbs::asks::question_json;
use crate::commands::verbs::clients::Viewing;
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
    "typist_changed",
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

    pub(super) fn of_client(word: &str, human: String, fields: Value) -> Self {
        let mut json = fields;
        json["event"] = word.into();
        Self {
            word: word.to_owned(),
            human,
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
    /// Counts the readings.
    reading: u32,
}

/// How the program of a block ended, in the words of [`Line`].
type End = (&'static str, Option<i32>);

#[derive(Default)]
struct Had {
    at: String,
    session: Option<SessionKey>,
    /// The last reading that had it.
    reading: u32,
    /// How it ended, when a reading says that it left.
    end: Option<End>,
    /// What follows from here on is of this run, but the activity, the title
    /// and the directory.
    run: Option<RunId>,
    activity: Option<&'static str>,
    title: Option<String>,
    directory: Option<String>,
    outcome: Option<&'static str>,
    /// The questions that are open.
    asks: Vec<(AskId, u64)>,
    /// How many commands of its shell are over.
    commands: u64,
    /// Who typed last.
    typed: Option<wire::Kept<wire::LastTyped>>,
}

impl Had {
    /// Another run counts its questions and commands from the start.
    fn runs(&mut self, run: Option<RunId>) {
        if self.run != run {
            self.run = run;
            self.outcome = None;
            self.asks.clear();
            self.commands = 0;
        }
    }

    /// What its creator says of its own. A command may be known already from
    /// a reading that was ahead of the event.
    fn custom(&mut self, name: &str, body: Option<&wire::Opaque>) -> Option<Line> {
        let read = |body: &wire::Opaque| serde_json::from_slice(&body.bytes).ok();
        if name == terminal::COMMAND_FINISHED
            && let Some(commands) = body.and_then(read)
        {
            return self.finished(commands);
        }
        Some(own(&self.at, name, body))
    }

    /// The last command, when it was not told yet.
    fn finished(&mut self, commands: Commands) -> Option<Line> {
        if commands.over <= self.commands {
            return None;
        }
        self.commands = commands.over;
        let code = commands.last.exit_code;
        Some(Line::exit(&self.at, terminal::COMMAND_FINISHED, code))
    }

    /// Who typed last, when that is another than before.
    fn typed(&mut self, typed: Option<&wire::Kept<wire::LastTyped>>) -> Option<Line> {
        if self.typed.as_ref() == typed {
            return None;
        }
        self.typed = typed.cloned();
        let typed = typed?;
        let fields = json!({
            "client": typed.client.id,
            "client_name": typed.client.name,
            "platform": typed.platform,
            "remote": typed.remote,
        });
        let human = format!(" {}", quoted(&typed.client.name));
        let of = ("terminal", self.at.as_str());
        Some(Line::new(of, "typist_changed", &human, fields))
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
    pub(super) fn new(only: Option<&wire::Match>) -> Self {
        let had = only.map(|found| {
            let had = Had {
                at: format!("@{}", found.alias.0),
                ..Had::default()
            };
            (found.block.block, had)
        });
        Self {
            only: only.map(|found| found.block.block),
            blocks: had.into_iter().collect(),
            ..Self::default()
        }
    }

    /// What a client shows, or `None` for nothing.
    pub(super) fn viewing(&self, line: &wire::ClientLine) -> Option<Viewing> {
        let had = line.block.and_then(|block| self.blocks.get(&block.block));
        Some(Viewing {
            session: self.sessions.get(&line.session?).cloned(),
            tab: line.tab.map(|tab| tab.to_string()),
            pane: had.map(|had| had.at.clone()),
        })
    }

    /// Everything is read again.
    pub(super) const fn begin(&mut self) {
        self.reading += 1;
    }

    /// The one block, when this reading lacks it.
    pub(super) fn lost(&self) -> Option<BlockKey> {
        let only = self.only?;
        let had = self.blocks.get(&only)?;
        (had.reading != self.reading).then_some(only)
    }

    /// The blocks that this reading lacks. Only once all of it is there: one
    /// that moved is in another session.
    pub(super) fn gone(&mut self) -> Vec<Line> {
        let now = self.reading;
        let gone = self.blocks.extract_if(.., |_, had| had.reading != now);
        gone.flat_map(|(_, had)| ended(&had, had.end)).collect()
    }

    /// Let go of the sessions that are not there any more.
    pub(super) fn keep(&mut self, there: &BTreeSet<SessionKey>) -> Vec<Line> {
        let had: BTreeSet<_> = self.sessions.keys().copied().collect();
        let gone = had.difference(there);
        gone.filter_map(|key| self.unlisted(*key)).collect()
    }

    pub(super) fn unlisted(&mut self, key: SessionKey) -> Option<Line> {
        let name = self.sessions.remove(&key)?;
        Some(of_session(key, "session_deleted", &name))
    }

    fn session_gone(&mut self, key: SessionKey) -> Vec<Line> {
        let theirs = |_: &BlockKey, had: &mut Had| had.session == Some(key);
        let closed = self.blocks.extract_if(.., theirs);
        let mut lines: Vec<_> = closed.flat_map(|(_, had)| ended(&had, None)).collect();
        lines.extend(self.unlisted(key));
        lines
    }

    /// What a reading of a session has that was not known, and the other way
    /// round. Nobody is told of the first one.
    pub(super) fn read(&mut self, now: &SessionView) -> Vec<Line> {
        for left in &now.left {
            if let Some(had) = self.blocks.get_mut(&left.block) {
                had.end = left_with(left.why.known());
            }
        }
        let mut lines: Vec<_> = self.session(&now.session).into_iter().collect();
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
        let commands = one.status.as_deref().and_then(commands_of);
        let finished = commands.and_then(|commands| had.finished(commands));
        // Those of a new one ended before anybody here knew of it.
        lines.extend(finished.filter(|_| !is_new));
        lines.extend(had.typed(one.typed.as_ref()).filter(|_| !is_new));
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
            Change::BlockGone { block, left } => {
                let why = left.as_deref().and_then(|left| left.why.known());
                if let Some(to) = moves_to(why) {
                    // It comes there as it was.
                    if let Some(had) = self.blocks.get_mut(block) {
                        had.session = Some(to);
                    }
                    return Vec::new();
                }
                let had = self.blocks.remove(block);
                had.map_or_default(|had| ended(&had, left_with(why)))
            }
            Change::Status { block, status } => self.status(*block, status),
            Change::Typed { block, typed } => {
                let had = self.blocks.get_mut(block);
                had.and_then(|had| had.typed(Some(typed)))
                    .into_iter()
                    .collect()
            }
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
                had.and_then(|had| had.custom(name, event.body.as_ref()))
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
        let to = moves_to(left.as_deref()?.why.known());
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
        had.reading = self.reading;
        had.end = None;
        had.runs(block.run.as_ref().map(|run| run.id));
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
    let human = format!(" {}", quoted(&ask.title));
    Line::new(("terminal", at), "asked", &human, question_json(ask))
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

const fn over(outcome: &Outcome) -> Option<End> {
    match outcome {
        Outcome::Exited { code } => Some(("exited", Some(*code))),
        Outcome::Signaled { .. } => Some(("killed", None)),
        _ => None,
    }
}

/// The session it is in now. None that this viewer can see is as if it closed.
fn moves_to(why: Option<&wire::LeftWhy>) -> Option<SessionKey> {
    match why? {
        wire::LeftWhy::Moved { to } => *to,
        _ => None,
    }
}

/// A block that goes with its program is told of once by the server, and here
/// twice as on 1.x: the program is over, and the pane is closed.
fn ended(had: &Had, end: Option<End>) -> Vec<Line> {
    let untold = end.filter(|_| had.outcome.is_none());
    let over = untold.map(|(word, code)| Line::exit(&had.at, word, code));
    let code = end.and_then(|(_, code)| code);
    over.into_iter()
        .chain([pane_closed(&had.at, code)])
        .collect()
}

fn left_with(why: Option<&wire::LeftWhy>) -> Option<End> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever answers from here knows what they allow, and whether they can.
    #[test]
    fn a_question_is_told_with_all_that_it_says() -> serde_json::Result<()> {
        let options = json!([
            { "id": "once", "label": "Allow once", "note": null },
            { "id": "always", "label": "Always allow", "note": "rm *" },
        ]);
        let mut ask = json!({
            "id": "per_1", "revision": 2, "title": "Allow shell?",
            "body": "Directory: /a\n\ncd b && rm -rf *",
            "form": { "choice": { "options": options, "many": false, "custom": false } },
            "open_in": null, "answerable": true, "until": null, "exact": true,
        });
        let told = |ask: &Value| wire::Ask::deserialize(ask).map(|ask| asked("@1", &ask).json);
        let mut all = json!({
            "event": "asked", "terminal": "@1", "id": "per_1", "revision": 2,
            "question": "Allow shell?", "body": "Directory: /a\n\ncd b && rm -rf *",
            "suggestions": ["Allow once", "Always allow"], "notes": [null, "rm *"],
        });
        assert_eq!(told(&ask)?, all);
        ask["answerable"] = json!(false);
        all["answerable"] = json!(false);
        assert_eq!(told(&ask)?, all);
        Ok(())
    }
}

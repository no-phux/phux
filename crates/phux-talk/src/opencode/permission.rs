//! What the agent may not do without a yes, and all of it for the person who
//! is to say that.
//!
//! `OpenCode` names in `resources` what is asked, and that is not the whole: a
//! change is in the `metadata`, and a `cd` in a command is in neither. The rest
//! is found where its own terminal program finds it, in the use of the tool
//! that `source` names.
//!
//! The body says in its first lines what it is about, one thing in each. Behind
//! the first empty line stands what would be done, as it is: the change, the
//! command, or what a tool is given.

use phux_protocol::text::plain_message;
use phux_resource::creator::AskForm;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::asks::{ALWAYS, ONCE, REJECT, Sent, named, option, some, whole};
use super::message::name;
use crate::Question;

/// Most bytes in the list of what "always" allows. Longer, nobody reads it.
const MAX_SAVED_BYTES: usize = 2 * 1024;
/// What asks for a change of files.
const EDIT: &str = "edit";

/// The agent may not do something without a yes.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Permission {
    id: String,
    #[serde(rename = "sessionID")]
    pub(super) session: String,
    action: String,
    #[serde(default)]
    resources: Vec<String>,
    #[serde(default)]
    save: Vec<String>,
    message: Option<String>,
    // Of any form, so that one which phux does not know is asked nevertheless.
    #[serde(default)]
    metadata: Value,
    #[serde(default)]
    source: Value,
}

/// Where the use of a tool stands that asks.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(super) enum Source {
    Tool {
        #[serde(rename = "messageID")]
        message: String,
        id: String,
    },
}

/// The use of a tool, as the message has it.
#[derive(Debug, Deserialize)]
pub(super) struct Called {
    pub(super) id: String,
    name: String,
    state: Given,
}

#[derive(Debug, Deserialize)]
struct Given {
    status: String,
    #[serde(default)]
    input: Value,
}

/// What `OpenCode` says in other places of what is asked.
#[derive(Debug, Default)]
pub(super) struct Around {
    /// The use of the tool that asks.
    pub(super) called: Option<Called>,
    /// The directory of the session.
    pub(super) directory: Option<String>,
}

/// One file that is changed. All of this is there, or it is not shown.
#[derive(Debug, Deserialize)]
struct Changed {
    file: String,
    status: String,
    patch: String,
    additions: u64,
    deletions: u64,
}

/// What is asked, whole.
#[derive(Debug)]
struct Shown {
    about: Vec<String>,
    does: String,
}

impl Permission {
    /// Where the rest of it is to be looked for. A change is all here.
    pub(super) fn source(&self) -> Option<Source> {
        if self.action == EDIT {
            return None;
        }
        Source::deserialize(&self.source).ok()
    }

    /// Whether it is about a command, which runs in the directory of its session.
    pub(super) fn is_shell(&self) -> bool {
        is_shell(&self.action)
    }

    /// What says no to it.
    pub(super) fn rejection(&self) -> Sent {
        Sent::of(
            &self.session,
            "permission",
            &self.id,
            json!({ "decision": REJECT }),
        )
    }

    /// It as a question. `child` when one asks that the agent started.
    pub(super) fn question(self, around: Around, child: bool) -> Option<Question> {
        let id = named(&self.id)?;
        let mut options = vec![option(ONCE, "Allow once", None)];
        let saved: Vec<_> = self.save.iter().map(|what| plain_message(what)).collect();
        let saved = saved.join(", ");
        if !saved.is_empty() && saved.len() <= MAX_SAVED_BYTES {
            options.push(option(ALWAYS, "Always allow", Some(saved)));
        }
        options.push(option(REJECT, "Reject", None));
        let title = name(&format!("Allow {}?", self.action));
        let shown = self.shown(around);
        Some(whole(Question {
            id,
            title,
            answerable: shown.is_some(),
            body: shown.and_then(|shown| shown.body(self.message.as_deref(), child)),
            form: AskForm::Choice {
                options,
                many: false,
                custom: false,
            },
        }))
    }

    /// All that it would do, or `None` when a part of that is not known.
    fn shown(&self, around: Around) -> Option<Shown> {
        if self.is_shell() {
            return self.command(around);
        }
        let mut about: Vec<_> = self.resources.iter().map(|what| in_a_line(what)).collect();
        about.retain(|line| !line.trim().is_empty());
        let does = if self.action == EDIT {
            self.change()?
        } else {
            self.given(around)?
        };
        Some(Shown { about, does })
    }

    /// The change of every file.
    fn change(&self) -> Option<String> {
        let files = self.metadata.get("files");
        let files = files.and_then(|files| Vec::<Changed>::deserialize(files).ok());
        let patches = files.and_then(|files| {
            let patches: Option<Vec<_>> = files.into_iter().map(Changed::text).collect();
            some(patches?.join("\n"))
        });
        patches.or_else(|| some(self.metadata.get("diff")?.as_str()?.to_owned()))
    }

    /// The command as the shell gets it, and where. What is in `resources` is
    /// taken out of it, so a command without that is another one: a plugin may
    /// have changed it.
    fn command(&self, around: Around) -> Option<Shown> {
        let input = around.called.and_then(Called::input);
        let input = input
            .filter(|(name, _)| is_shell(name))
            .map(|(_, input)| input);
        let text = |key: &str| input.as_ref()?.get(key)?.as_str().map(str::to_owned);
        // One that nobody watches is asked for without a tool.
        let of_none = || Some(self.metadata.get("command")?.as_str()?.to_owned());
        let command = text("command").or_else(of_none).and_then(some)?;
        if !self.resources.iter().all(|part| command.contains(part)) {
            return None;
        }
        let directory = match (text("workdir"), around.directory) {
            (Some(own), _) if own.starts_with(['/', '~']) => in_a_line(&own),
            (Some(own), Some(from)) => format!("{}, from {}", in_a_line(&own), in_a_line(&from)),
            (None, Some(directory)) => in_a_line(&directory),
            (_, None) => return None,
        };
        Some(Shown {
            about: vec![format!("Directory: {directory}")],
            does: command,
        })
    }

    /// What a tool is given, each part in a line of its own.
    fn given(&self, around: Around) -> Option<String> {
        let mut parts = Vec::new();
        let mut add = |all: Map<String, Value>| {
            for part in all {
                if !parts.contains(&part) {
                    parts.push(part);
                }
            }
        };
        let mut more = match &self.metadata {
            Value::Null => Map::new(),
            Value::Object(more) => more.clone(),
            _ => return None,
        };
        // What a tool of another server is given stands one deeper.
        if let Some(input) = self.metadata.get("input").and_then(Value::as_object) {
            more.remove("input");
            add(input.clone());
        }
        add(more);
        if !self.source.is_null() {
            let (_, input) = around.called.and_then(Called::input)?;
            add(input);
        }
        let lines = parts.into_iter().map(|(key, value)| match value {
            Value::String(text) => format!("{}: {text}", in_a_line(&key)),
            value => format!("{}: {value}", in_a_line(&key)),
        });
        Some(lines.collect::<Vec<_>>().join("\n"))
    }
}

impl Called {
    /// Which tool, and what it is given, once that is all there.
    fn input(self) -> Option<(String, Map<String, Value>)> {
        match self.state.input {
            Value::Object(input) if self.state.status != "streaming" => Some((self.name, input)),
            _ => None,
        }
    }
}

impl Changed {
    fn text(self) -> Option<String> {
        let patch = some(self.patch)?;
        if patch.lines().any(|line| line.starts_with("@@")) {
            return Some(patch);
        }
        // It is moved, or it was or becomes empty.
        let no_line = self.additions + self.deletions == 0;
        let (file, status) = (self.file, self.status);
        no_line.then(|| format!("{patch}{file}: {status}, with no line changed\n"))
    }
}

impl Shown {
    fn body(self, message: Option<&str>, child: bool) -> Option<String> {
        let mut lines = Vec::new();
        if child {
            lines.push("Asked by an agent that this one started".to_owned());
        }
        lines.extend(message.map(in_a_line).and_then(some));
        lines.extend(self.about);
        let does = self.does.trim_end();
        if !does.is_empty() {
            lines.extend([String::new(), plain_message(does)]);
        }
        some(lines.join("\n"))
    }
}

fn is_shell(name: &str) -> bool {
    matches!(name, "shell" | "bash")
}

/// `text` with everything in it to be seen, in one line.
fn in_a_line(text: &str) -> String {
    plain_message(text).replace('\n', "\\n")
}

#[cfg(test)]
#[path = "permission_tests.rs"]
mod tests;

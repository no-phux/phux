//! What `OpenCode`'s messages are in the words of a talk.
//!
//! What only the model reads is left out: the text of a `system` message, and
//! that of a `synthetic` one which describes itself to nobody.

use phux_protocol::v2::agent::FreshModel;
use phux_protocol::v2::talk::{
    Entry, MAX_NAME_BYTES, MAX_OUTPUT_BYTES, MAX_SUMMARY_BYTES, MAX_TEXT_BYTES, Role, Tool,
    ToolStatus,
};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use crate::words;

/// One message, as `GET /api/session/{id}/message` gives it.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(super) enum Message {
    User {
        id: String,
        #[serde(flatten)]
        prompt: Prompt,
    },
    Synthetic {
        id: String,
        #[serde(flatten)]
        notice: Notice,
    },
    System {
        id: String,
        #[serde(flatten)]
        notice: Notice,
    },
    Skill {
        id: String,
        name: String,
    },
    Shell {
        id: String,
        command: String,
        status: String,
        exit: Option<Value>,
        output: Option<Printed>,
    },
    Assistant(Assistant),
    Compaction {
        id: String,
        status: String,
        error: Option<Failure>,
    },
    Idle {
        id: String,
        outcome: String,
        error: Option<Failure>,
    },
    #[serde(other)]
    Other,
}

/// What a person said.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Prompt {
    text: String,
    #[serde(default)]
    files: Vec<File>,
}

/// What comes with it, without what is in it.
#[derive(Debug, Deserialize)]
struct File {
    name: Option<String>,
    mime: Option<String>,
}

/// What another program said to the model.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Notice {
    description: Option<String>,
    metadata: Option<Child>,
}

/// Which subagent it is of.
#[derive(Debug, Deserialize)]
struct Child {
    agent: Option<Value>,
    state: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Printed {
    output: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Failure {
    pub(super) message: String,
}

/// What the agent said and did in one step.
#[derive(Debug, Deserialize)]
pub(super) struct Assistant {
    id: String,
    pub(super) agent: Option<String>,
    pub(super) model: Option<Model>,
    #[serde(default)]
    content: Vec<Part>,
    time: Times,
    finish: Option<IgnoredAny>,
    retry: Option<Retry>,
}

#[derive(Debug, Deserialize)]
struct Retry {
    error: Failure,
}

#[derive(Debug, Deserialize)]
struct Times {
    streamed: Option<IgnoredAny>,
    completed: Option<IgnoredAny>,
}

/// Which model, as `OpenCode` names it.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Model {
    id: String,
    variant: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Part {
    Text {
        text: String,
    },
    Reasoning {
        text: String,
        time: Option<Times>,
    },
    Tool {
        id: String,
        name: String,
        state: Doing,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct Doing {
    status: String,
    input: Option<Value>,
    #[serde(default)]
    content: Vec<Given>,
    error: Option<Failure>,
}

/// A piece of what a tool gave.
#[derive(Debug, Deserialize)]
pub(super) struct Given {
    text: Option<String>,
}

impl From<&FreshModel> for Model {
    fn from(model: &FreshModel) -> Self {
        Self {
            id: model.id.clone(),
            variant: model.variant.clone(),
        }
    }
}

impl Model {
    pub(super) fn label(&self) -> String {
        let variant = self.variant.as_deref().filter(|name| *name != "default");
        variant.map_or_else(
            || name(&self.id),
            |variant| name(&format!("{} ({variant})", self.id)),
        )
    }
}

impl Message {
    /// Whether it is of this name.
    pub(super) fn is(&self, name: &str) -> bool {
        match self {
            Self::User { id, .. }
            | Self::Synthetic { id, .. }
            | Self::System { id, .. }
            | Self::Skill { id, .. }
            | Self::Shell { id, .. }
            | Self::Assistant(Assistant { id, .. })
            | Self::Compaction { id, .. }
            | Self::Idle { id, .. } => id == name,
            Self::Other => false,
        }
    }

    /// Whether more of it comes. Then the events say what.
    pub(super) const fn is_open(&self) -> bool {
        matches!(self, Self::Assistant(said) if said.is_open())
    }

    /// What it shows, in its order.
    pub(super) fn entries(self) -> Vec<Entry> {
        match self {
            Self::User { id, prompt } => vec![prompt.entry(&id, false)],
            Self::Synthetic { id, notice } | Self::System { id, notice } => {
                notice.entry(&id, false).into_iter().collect()
            }
            Self::Skill { id, name } => vec![system(&id, &format!("Skill: {name}"))],
            Self::Shell {
                id,
                command,
                status,
                exit,
                output,
            } => {
                let status = match status.as_str() {
                    "running" => ToolStatus::Running,
                    "exited" if exit.as_ref().and_then(Value::as_i64) == Some(0) => ToolStatus::Ok,
                    _ => ToolStatus::Error,
                };
                let output = output.map_or_default(|printed| printed.output);
                let summary = words::one_line(&command, MAX_SUMMARY_BYTES);
                vec![tool(&id, "shell", summary, status, &output)]
            }
            Self::Assistant(said) => said.entries(),
            Self::Compaction { id, status, error } => vec![compaction(&id, &status, error)],
            Self::Idle { id, outcome, error } => ending(&id, &outcome, error).into_iter().collect(),
            Self::Other => Vec::new(),
        }
    }
}

impl Prompt {
    /// It as an entry, `queued` as long as the agent did not take it.
    pub(super) fn entry(self, id: &str, queued: bool) -> Entry {
        let mut text = self.text;
        for file in self.files {
            let Some(name) = file.name.or(file.mime) else {
                continue;
            };
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&words::one_line(&name, MAX_NAME_BYTES));
        }
        Entry {
            queued,
            ..said(id, Role::User, &text, true)
        }
    }
}

impl Notice {
    /// It as an entry, when it is for a person too.
    pub(super) fn entry(self, id: &str, queued: bool) -> Option<Entry> {
        let mut text = self.description.filter(|text| !text.trim().is_empty())?;
        let child = self.metadata.map(|child| (child.agent, child.state));
        if let Some((Some(Value::String(agent)), Some(Value::String(state)))) = child {
            text = format!("{agent}: {text} ({state})");
        }
        Some(Entry {
            queued,
            ..system(id, &text)
        })
    }
}

impl Assistant {
    const fn is_open(&self) -> bool {
        self.time.completed.is_none() && self.finish.is_none()
    }

    fn entries(self) -> Vec<Entry> {
        let open = self.is_open();
        let writes = open && self.time.streamed.is_none();
        let (mut texts, mut thoughts) = (0, 0);
        let mut entries = Vec::new();
        for part in self.content {
            entries.push(match part {
                Part::Text { text } => {
                    texts += 1;
                    let id = part_id(&self.id, Role::Assistant, texts - 1);
                    said(&id, Role::Assistant, &text, !writes)
                }
                Part::Reasoning { text, time } => {
                    thoughts += 1;
                    let id = part_id(&self.id, Role::Thinking, thoughts - 1);
                    let over = time.is_some_and(|time| time.completed.is_some());
                    said(&id, Role::Thinking, &text, over || !writes)
                }
                Part::Tool { id, name, state } => state.entry(&tool_id(&self.id, &id), &name, open),
                Part::Other => continue,
            });
        }
        entries.retain(|entry| !entry.is_final || entry.tool.is_some() || !is_blank(entry));
        if let Some(retry) = self.retry.filter(|_| open) {
            entries.push(retrying(&self.id, &retry.error));
        }
        entries
    }
}

impl Doing {
    fn entry(self, id: &str, name: &str, open: bool) -> Entry {
        let status = match self.status.as_str() {
            "completed" => ToolStatus::Ok,
            "error" => ToolStatus::Error,
            _ if open => ToolStatus::Running,
            // The step is over, and nobody said how this ended.
            _ => ToolStatus::Error,
        };
        let summary = self.input.as_ref().map_or_default(summary);
        let output = output(self.content, self.error);
        tool(id, name, summary, status, &output)
    }
}

/// Whether there is nothing to see in it.
pub(super) fn is_blank(entry: &Entry) -> bool {
    entry.text.trim().is_empty()
}

/// The name of a part of a message. `OpenCode` counts texts and thoughts apart.
pub(super) fn part_id(message: &str, role: Role, ordinal: usize) -> String {
    let kind = if role == Role::Thinking {
        "reasoning"
    } else {
        "text"
    };
    name(&format!("{message}/{kind}/{ordinal}"))
}

pub(super) fn tool_id(message: &str, call: &str) -> String {
    name(&format!("{message}/{call}"))
}

fn retry_id(message: &str) -> String {
    name(&format!("{message}/retry"))
}

/// That a step did not work and is tried again.
pub(super) fn retrying(message: &str, error: &Failure) -> Entry {
    let text = format!("Trying again: {}", error.message);
    system(&retry_id(message), &text)
}

/// The name of what [`retrying`] says of this message.
pub(super) fn retrying_id(message: &str) -> String {
    retry_id(message)
}

/// A name, or another text that is one line and short.
pub(super) fn name(text: &str) -> String {
    words::one_line(text, MAX_NAME_BYTES)
}

/// Something that was said, clean and within its limit.
pub(super) fn said(id: &str, role: Role, text: &str, is_final: bool) -> Entry {
    let mut text = words::clean(text);
    let truncated = words::clip(&mut text, MAX_TEXT_BYTES);
    Entry {
        id: name(id),
        role,
        text,
        truncated,
        is_final,
        queued: false,
        tool: None,
    }
}

pub(super) fn system(id: &str, text: &str) -> Entry {
    said(id, Role::System, text, true)
}

/// The use of a tool, with the end of what it gave.
pub(super) fn tool(
    id: &str,
    called: &str,
    summary: String,
    status: ToolStatus,
    output: &str,
) -> Entry {
    let mut output = words::clean(output);
    Entry {
        truncated: words::clip_front(&mut output, MAX_OUTPUT_BYTES),
        tool: Some(Tool {
            name: name(called),
            summary,
            status,
            output,
        }),
        ..said(id, Role::Tool, "", status != ToolStatus::Running)
    }
}

/// What a tool gave, and why it failed.
pub(super) fn output(given: Vec<Given>, error: Option<Failure>) -> String {
    let texts = given.into_iter().filter_map(|given| given.text);
    let all: Vec<_> = texts.chain(error.map(|error| error.message)).collect();
    all.join("\n")
}

fn ending(id: &str, outcome: &str, error: Option<Failure>) -> Option<Entry> {
    match outcome {
        "failed" => {
            let why = error.map_or_else(|| "It failed".to_owned(), |error| error.message);
            Some(system(id, &why))
        }
        "interrupted" => Some(system(id, "Interrupted")),
        _ => None,
    }
}

fn compaction(id: &str, status: &str, error: Option<Failure>) -> Entry {
    let is_final = status != "running";
    let text = match status {
        "running" => "Compacting the conversation".to_owned(),
        "completed" => "The conversation was compacted".to_owned(),
        _ => {
            let why = error.map_or_default(|error| error.message);
            format!("The conversation was not compacted. {why}")
        }
    };
    Entry {
        is_final,
        ..system(id, &text)
    }
}

/// What says most about a call, the best first.
const TELLING: [&str; 10] = [
    "command",
    "pattern",
    "path",
    "file_path",
    "url",
    "query",
    "description",
    "id",
    "code",
    "prompt",
];

/// What a tool was asked, in one line.
pub(super) fn summary(input: &Value) -> String {
    let named = |key: &&str| input.get(key).and_then(Value::as_str);
    let line = |text: &str| words::one_line(text, MAX_SUMMARY_BYTES);
    if let Some(text) = TELLING.iter().find_map(named) {
        return line(text);
    }
    if let Some(asked) = input.pointer("/questions/0/question") {
        return asked.as_str().map_or_default(line);
    }
    let fields = input.as_object().into_iter().flatten();
    let simple = fields.filter_map(|(key, value)| match value {
        Value::String(text) => Some(format!("{key}={}", words::one_line(text, 80))),
        Value::Number(_) | Value::Bool(_) => Some(format!("{key}={value}")),
        _ => None,
    });
    line(&simple.collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;

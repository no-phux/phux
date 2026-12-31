//! The lines of the Agent Client Protocol, version 1, as far as they tell what
//! was said (<https://agentclientprotocol.com>). phux is the client.
//!
//! It loads one session and hears of it. It never prompts, offers nothing that
//! the other side could use, and allows nothing that it asks.

use std::path::Path;

use phux_protocol::v2::talk::{
    Entry, MAX_NAME_BYTES, MAX_OUTPUT_BYTES, MAX_SUMMARY_BYTES, MAX_TEXT_BYTES, Phase, Role, State,
    Tool, ToolStatus,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};

use crate::picture::Picture;
use crate::program::Over;
use crate::words;

const VERSION: u64 = 1;

/// The requests of phux, by their number.
const INITIALIZE: u64 = 0;
const LOAD: u64 = 1;

/// Our own word, which ACP leaves room for: what was said is another one now,
/// as when a person went back in it. phux loads the session again.
const CHANGED: &str = "_phux/session/changed";

const UNKNOWN: &str = "phux does not understand the program that reads this conversation";
const OTHER_VERSION: &str = "the program that reads this conversation speaks no version 1 of ACP";
const CANT_LOAD: &str = "the program that reads this conversation can't load one";
const REFUSED: &str = "the program can't read this conversation";

/// The method of an agent that is not there.
const NO_METHOD: i32 = -32601;

/// What a tool is called until its name is known.
const NAMELESS: &str = "tool";

/// What to do after a line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    Nothing,
    /// Give it this line.
    Answer(Vec<u8>),
    /// What there is has to be loaded: [`Speaks::loads`].
    Load,
}

/// The client's side of one session.
#[derive(Debug)]
pub(crate) struct Speaks {
    pub(crate) picture: Picture,
    session: String,
    cwd: String,
    stands: Stands,
    /// The message that text without a name belongs to.
    last: Option<(Role, String)>,
    /// Counts the messages without a name.
    unnamed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    Begins,
    Loads,
    /// What it loads is old already.
    LoadsOld,
    /// What was loaded is old.
    Old,
    /// All that there was is known.
    Loaded,
}

/// A request, a notice or an answer.
#[derive(Deserialize)]
struct Message<'a> {
    #[serde(default, borrow)]
    id: Option<&'a RawValue>,
    method: Option<String>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<Failure>,
}

#[derive(Deserialize)]
struct Failure {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Initialized {
    protocol_version: u64,
    #[serde(default)]
    agent_capabilities: Can,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Can {
    load_session: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Notice {
    session_id: String,
    update: Update,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "sessionUpdate")]
enum Update {
    UserMessageChunk(Part),
    AgentMessageChunk(Part),
    AgentThoughtChunk(Part),
    ToolCall(Call),
    #[serde(rename = "tool_call_update")]
    MoreOfToolCall(Call),
    #[serde(rename = "session_info_update")]
    SessionInfo {
        title: Option<String>,
    },
    /// Nothing of what was said.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    content: Content,
    message_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
enum Content {
    Text {
        text: String,
    },
    ResourceLink {
        name: String,
    },
    Image,
    #[serde(other)]
    Other,
}

/// A use of a tool, or what is new of it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Call {
    tool_call_id: String,
    title: Option<String>,
    name: Option<String>,
    kind: Option<String>,
    status: Option<String>,
    content: Option<Vec<Gave>>,
    raw_output: Option<Value>,
}

/// A part of what a tool gave.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
enum Gave {
    Content {
        content: Content,
    },
    Diff {
        path: String,
    },
    #[serde(other)]
    Other,
}

impl Speaks {
    pub(crate) fn new(session: String, cwd: &Path) -> Self {
        Self {
            picture: Picture::default(),
            session,
            cwd: cwd.to_string_lossy().into_owned(),
            stands: Stands::Begins,
            last: None,
            unnamed: 0,
        }
    }

    /// The first line.
    pub(crate) fn begins() -> Vec<u8> {
        let me = json!({ "name": "phux", "version": env!("CARGO_PKG_VERSION") });
        let params = json!({
            "protocolVersion": VERSION, "clientCapabilities": {}, "clientInfo": me
        });
        asks(INITIALIZE, "initialize", &params)
    }

    /// Whether all that there was is known.
    pub(crate) fn is_loaded(&self) -> bool {
        self.stands == Stands::Loaded
    }

    /// Takes a line of the other side.
    pub(crate) fn hears(&mut self, line: &[u8]) -> Result<Heard, Over> {
        let message: Message<'_> = serde_json::from_slice(line).map_err(|_| UNKNOWN)?;
        match (message.method.as_deref(), message.id) {
            (Some(method), Some(id)) => Ok(Heard::Answer(answers(method, id))),
            (Some("session/update"), None) => {
                let notice = message
                    .params
                    .map(|params| serde_json::from_str(params.get()));
                self.updates(notice.ok_or(UNKNOWN)?.map_err(|_| UNKNOWN)?);
                Ok(Heard::Nothing)
            }
            (Some(CHANGED), None) => Ok(self.is_changed()),
            (Some(_), None) => Ok(Heard::Nothing),
            (None, Some(id)) => self.is_answered(id.get(), &message),
            (None, None) => Err(UNKNOWN.into()),
        }
    }

    const fn is_changed(&mut self) -> Heard {
        match self.stands {
            // It is shown until it is loaded again.
            Stands::Loaded => return Heard::Load,
            Stands::Loads => self.stands = Stands::LoadsOld,
            Stands::Begins | Stands::LoadsOld | Stands::Old => {}
        }
        Heard::Nothing
    }

    /// The line that has it say what there is, in place of what is here. Not
    /// while it loads.
    pub(crate) fn loads(&mut self) -> Vec<u8> {
        self.stands = Stands::Loads;
        self.picture.begin(Vec::new(), false);
        self.last = None;
        let params = json!({ "sessionId": self.session, "cwd": self.cwd, "mcpServers": [] });
        asks(LOAD, "session/load", &params)
    }

    fn is_answered(&mut self, id: &str, message: &Message<'_>) -> Result<Heard, Over> {
        if let Some(Failure { message }) = &message.error {
            let says = words::one_line(message, MAX_NAME_BYTES);
            return Err(Over {
                why: REFUSED,
                says: (!says.is_empty()).then_some(says),
            });
        }
        let result = message.result.ok_or(UNKNOWN)?;
        match self.stands {
            Stands::Begins if id == INITIALIZE.to_string() => {
                let it: Initialized = serde_json::from_str(result.get()).map_err(|_| UNKNOWN)?;
                if it.protocol_version != VERSION {
                    return Err(OTHER_VERSION.into());
                }
                if !it.agent_capabilities.load_session {
                    return Err(CANT_LOAD.into());
                }
                self.stands = Stands::Old;
                Ok(Heard::Load)
            }
            Stands::LoadsOld if id == LOAD.to_string() => {
                self.stands = Stands::Old;
                Ok(Heard::Load)
            }
            Stands::Loads if id == LOAD.to_string() => {
                self.stands = Stands::Loaded;
                self.picture.set_state(State {
                    phase: Phase::Live,
                    ..self.picture.state().clone()
                });
                Ok(Heard::Nothing)
            }
            _ => Err(UNKNOWN.into()),
        }
    }

    fn updates(&mut self, notice: Notice) {
        // Another one is of an agent that this one started.
        if notice.session_id != self.session {
            return;
        }
        match notice.update {
            Update::UserMessageChunk(part) => self.says(Role::User, part),
            Update::AgentMessageChunk(part) => self.says(Role::Assistant, part),
            Update::AgentThoughtChunk(part) => self.says(Role::Thinking, part),
            Update::ToolCall(call) => self.uses(call, true),
            Update::MoreOfToolCall(call) => self.uses(call, false),
            Update::SessionInfo { title: Some(title) } => {
                let title = words::one_line(&title, MAX_NAME_BYTES);
                self.picture.set_state(State {
                    title: Some(title),
                    ..self.picture.state().clone()
                });
            }
            Update::SessionInfo { title: None } | Update::Other => {}
        }
    }

    /// A message, or more of one.
    fn says(&mut self, role: Role, part: Part) {
        let id = match (part.message_id, &self.last) {
            (Some(id), _) => named(role, &id),
            (None, Some((last, id))) if *last == role => Some(id.clone()),
            (None, _) => {
                self.unnamed += 1;
                Some(format!("n{}", self.unnamed))
            }
        };
        let Some(id) = id else {
            return;
        };
        self.last = Some((role, id.clone()));
        let mut text = words::clean(&part.content.words());
        if self.picture.get(&id).is_some() {
            self.picture.add(&id, &text);
            return;
        }
        let truncated = words::clip(&mut text, MAX_TEXT_BYTES);
        self.picture.put(Entry {
            id,
            role,
            text,
            truncated,
            // ACP does not say when a message is whole.
            is_final: true,
            queued: false,
            tool: None,
        });
    }

    fn uses(&mut self, call: Call, is_new: bool) {
        self.last = None;
        let Some(id) = named(Role::Tool, &call.tool_call_id) else {
            return;
        };
        let entry = match self.picture.get(&id) {
            Some(had) => had.clone(),
            None if is_new => a_tool(id),
            // The limits took it.
            None => return,
        };
        self.picture.put(call.goes_into(entry));
    }
}

impl Content {
    fn words(self) -> String {
        match self {
            Self::Text { text } => text,
            Self::ResourceLink { name } => format!("[{name}]"),
            Self::Image => "[image]".to_owned(),
            Self::Other => String::new(),
        }
    }
}

impl Call {
    /// What it says takes the place of what was there.
    fn goes_into(self, mut entry: Entry) -> Entry {
        let Some(tool) = &mut entry.tool else {
            return entry;
        };
        // The kind is only for one without a name.
        let kind = self.kind.filter(|_| tool.name == NAMELESS);
        if let Some(name) = self.name.or(kind) {
            tool.name = words::one_line(&name, MAX_NAME_BYTES);
        }
        if let Some(title) = self.title {
            tool.summary = words::one_line(&title, MAX_SUMMARY_BYTES);
        }
        if let Some(status) = self.status {
            tool.status = match status.as_str() {
                "completed" => ToolStatus::Ok,
                "failed" => ToolStatus::Error,
                _ => ToolStatus::Running,
            };
        }
        if let Some(output) = output(self.content, self.raw_output) {
            tool.output = words::clean(&output);
            entry.truncated = words::clip_front(&mut tool.output, MAX_OUTPUT_BYTES);
        }
        entry.is_final = tool.status != ToolStatus::Running;
        entry
    }
}

/// What a tool gave. `None` when nothing is said of that.
fn output(content: Option<Vec<Gave>>, raw: Option<Value>) -> Option<String> {
    if let Some(content) = content.filter(|content| !content.is_empty()) {
        let parts = content.into_iter().map(|gave| match gave {
            Gave::Content { content } => content.words(),
            Gave::Diff { path } => path,
            Gave::Other => String::new(),
        });
        let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
        return Some(parts.join("\n"));
    }
    match raw? {
        Value::Null => None,
        Value::String(text) => Some(text),
        other => Some(other.to_string()),
    }
}

fn a_tool(id: String) -> Entry {
    Entry {
        id,
        role: Role::Tool,
        text: String::new(),
        truncated: false,
        is_final: false,
        queued: false,
        tool: Some(Tool {
            name: NAMELESS.to_owned(),
            summary: String::new(),
            status: ToolStatus::Running,
            output: String::new(),
        }),
    }
}

/// Its name among all entries: one of a tool may be that of a message too.
/// `None` for one that is too long to keep.
fn named(role: Role, id: &str) -> Option<String> {
    let of = match role {
        Role::User => 'u',
        Role::Assistant => 'a',
        Role::Thinking => 't',
        Role::Tool => 'c',
        Role::System => 's',
    };
    (id.len() < MAX_NAME_BYTES).then(|| format!("{of}{id}"))
}

fn asks(id: u64, method: &str, params: &Value) -> Vec<u8> {
    let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    line.to_string().into_bytes()
}

/// No to whatever it asks for.
fn answers(method: &str, id: &RawValue) -> Vec<u8> {
    let line = if method == "session/request_permission" {
        json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": { "outcome": "cancelled" } } })
    } else {
        let error = json!({ "code": NO_METHOD, "message": "Method not found" });
        json!({ "jsonrpc": "2.0", "id": id, "error": error })
    };
    line.to_string().into_bytes()
}

#[cfg(test)]
#[path = "acp_tests.rs"]
mod tests;

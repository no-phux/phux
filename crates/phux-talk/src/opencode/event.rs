//! What `OpenCode`'s stream of events says, as far as a talk needs it.

use phux_protocol::v2::talk::{Role, ToolStatus};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use serde_json::value::RawValue;

use super::asks::Form;
use super::message::{
    Failure, Given, Model, Notice, Prompt, output, part_id, retrying_id, summary, tool_id,
};
use super::permission::Permission;

/// Something that happened in a session.
#[derive(Debug)]
pub(super) struct Event {
    /// Which.
    pub(super) session: String,
    /// The number that `OpenCode` gave it there. Some numbers are never told.
    pub(super) number: Option<u64>,
    pub(super) what: What,
}

/// What happened.
#[derive(Debug)]
pub(super) enum What {
    /// It began, and this one began it.
    Created(Option<String>),
    Deleted,
    Title(String),
    Agent(String),
    Model(Model),
    /// The agent works now.
    Works,
    /// It does not any more. When that is not `well`, a message says why.
    Rests {
        well: bool,
    },
    /// Something waits for the agent.
    Waits {
        id: String,
        item: Item,
    },
    Taken(String),
    Cancelled(String),
    /// A message of the agent began.
    Step {
        agent: Option<String>,
        model: Option<Model>,
    },
    /// A text or a thought began.
    Began {
        id: String,
        role: Role,
    },
    More {
        id: String,
        text: String,
    },
    /// It is all there: this is the whole text.
    Ended {
        id: String,
        role: Role,
        text: String,
    },
    Tool {
        id: String,
        name: String,
    },
    Called {
        id: String,
        summary: String,
    },
    Gave {
        id: String,
        status: ToolStatus,
        output: String,
    },
    Retries {
        message: String,
        error: Failure,
    },
    /// The entry of this name says something that is over.
    Past(String),
    /// Messages came that only a new reading of the newest gives.
    Newest,
    /// Messages went, so all has to be read.
    All,
    Asks(Permission),
    AsksForm(Form),
    /// The question of this name is over.
    Answered(String),
    /// Nothing that a talk shows.
    Nothing,
}

/// What waits.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "kebab-case")]
pub(super) enum Item {
    User(Prompt),
    Synthetic(Notice),
    Compaction(IgnoredAny),
    Move(IgnoredAny),
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
    durable: Option<Durable>,
}

#[derive(Deserialize)]
struct Durable {
    seq: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Of {
    #[serde(rename = "sessionID")]
    session: String,
}

#[derive(Deserialize)]
struct WithForm {
    form: Form,
}

/// The fields of all events of a session that a talk reads.
#[derive(Deserialize)]
struct Data {
    #[serde(rename = "parentID")]
    parent: Option<String>,
    title: Option<String>,
    agent: Option<String>,
    model: Option<Model>,
    #[serde(rename = "inboxID")]
    inbox: Option<String>,
    item: Option<Item>,
    #[serde(rename = "assistantMessageID")]
    message: Option<String>,
    #[serde(default)]
    ordinal: usize,
    delta: Option<String>,
    text: Option<String>,
    id: Option<String>,
    #[serde(rename = "requestID")]
    request: Option<String>,
    name: Option<String>,
    input: Option<Value>,
    #[serde(default)]
    content: Vec<Given>,
    error: Option<Failure>,
}

/// Whether `line` says that the stream is up.
pub(super) fn is_connected(line: &[u8]) -> bool {
    serde_json::from_slice::<Line<'_>>(line).is_ok_and(|line| line.kind == "server.connected")
}

/// Read one event. `None` for one that is of no session, and for one that says
/// nothing of this kind that phux knows.
pub(super) fn read(line: &[u8]) -> Option<Event> {
    let line: Line<'_> = serde_json::from_slice(line).ok()?;
    let data = line.data?.get();
    if line.kind == "form.created" {
        let form = serde_json::from_str::<WithForm>(data).ok()?.form;
        return Some(Event {
            session: form.session.clone(),
            number: None,
            what: What::AsksForm(form),
        });
    }
    let session = serde_json::from_str::<Of>(data).ok()?.session;
    let what = if line.kind == "permission.asked" {
        serde_json::from_str(data).ok().map(What::Asks)
    } else {
        what(line.kind, data)
    };
    if what.is_none() {
        tracing::debug!(kind = line.kind, "an event of OpenCode reads otherwise");
    }
    Some(Event {
        session,
        number: line.durable.map(|durable| durable.seq),
        what: what.unwrap_or(What::Nothing),
    })
}

fn what(kind: &str, data: &str) -> Option<What> {
    let read = || serde_json::from_str::<Data>(data).ok();
    if let Some(what) = plain(kind) {
        return Some(what);
    }
    match kind.strip_prefix("session.") {
        Some(kind) if kind.starts_with("tool.") => tool(kind, read()?),
        Some(kind) if kind.starts_with("text.") => said(kind, Role::Assistant, read()?),
        Some(kind) if kind.starts_with("reasoning.") => said(kind, Role::Thinking, read()?),
        Some(kind) => session(kind, read),
        None if matches!(kind, "form.replied" | "form.cancelled") => read()?.id.map(What::Answered),
        None if kind == "permission.replied" => read()?.request.map(What::Answered),
        None => Some(What::Nothing),
    }
}

/// Those that say it with their name alone.
fn plain(kind: &str) -> Option<What> {
    Some(match kind {
        "session.deleted" => What::Deleted,
        "session.execution.started" => What::Works,
        "session.execution.succeeded" => What::Rests { well: true },
        "session.execution.failed" | "session.execution.interrupted" => What::Rests { well: false },
        "session.synthetic"
        | "session.skill.activated"
        | "session.shell.started"
        | "session.shell.ended"
        | "session.compaction.started"
        | "session.compaction.ended"
        | "session.compaction.failed" => What::Newest,
        "session.revert.staged"
        | "session.revert.cleared"
        | "session.revert.committed"
        | "session.message.content.updated" => What::All,
        _ => return None,
    })
}

fn session(kind: &str, read: impl Fn() -> Option<Data>) -> Option<What> {
    match kind {
        "created" => Some(What::Created(read()?.parent)),
        "renamed" => read()?.title.map(What::Title),
        "agent.selected" => read()?.agent.map(What::Agent),
        "model.selected" => read()?.model.map(What::Model),
        "inbox.enqueued" => {
            let data = read()?;
            let (id, item) = data.inbox.zip(data.item)?;
            Some(What::Waits { id, item })
        }
        "inbox.delivered" => read()?.inbox.map(What::Taken),
        "inbox.cancelled" => read()?.inbox.map(What::Cancelled),
        "step.started" => {
            let Data { agent, model, .. } = read()?;
            Some(What::Step { agent, model })
        }
        "step.first-token" | "step.failed" | "step.ended" => {
            read()?.message.map(|id| What::Past(retrying_id(&id)))
        }
        "retry.scheduled" => {
            let data = read()?;
            let (message, error) = data.message.zip(data.error)?;
            Some(What::Retries { message, error })
        }
        _ => Some(What::Nothing),
    }
}

fn said(kind: &str, role: Role, data: Data) -> Option<What> {
    let id = part_id(&data.message?, role, data.ordinal);
    let (_, kind) = kind.split_once('.')?;
    match kind {
        "started" => Some(What::Began { id, role }),
        "delta" => data.delta.map(|text| What::More { id, text }),
        "ended" => data.text.map(|text| What::Ended { id, role, text }),
        _ => Some(What::Nothing),
    }
}

fn tool(kind: &str, data: Data) -> Option<What> {
    let id = tool_id(&data.message?, &data.id?);
    let gave = |status| What::Gave {
        id: id.clone(),
        status,
        output: output(data.content, data.error),
    };
    match kind {
        "tool.input.started" => data.name.map(|name| What::Tool { id, name }),
        "tool.called" => data.input.map(|input| What::Called {
            id,
            summary: summary(&input),
        }),
        "tool.success" => Some(gave(ToolStatus::Ok)),
        "tool.failed" => Some(gave(ToolStatus::Error)),
        _ => Some(What::Nothing),
    }
}

impl Event {
    /// Whether a talk with `root` may need it, before anybody knows whose
    /// session it is of.
    pub(super) fn matters_to(&self, root: &str) -> bool {
        self.session == root
            || matches!(
                self.what,
                What::Created(_)
                    | What::Works
                    | What::Rests { .. }
                    | What::Asks(_)
                    | What::AsksForm(_)
                    | What::Answered(_)
            )
    }
}

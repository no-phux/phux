//! A conversation with an agent, read and written without its terminal.
//!
//! It is an output of the session of an agent ([`super::agent`]), and says
//! nothing of which agent that is. As in [`super::terminal`], none of this is
//! in protocol 2: to it these are a creator's own names and bytes.
//!
//! A viewer gets a [`Cut`], which is all there is, and then [`Chunk`]s of what
//! changes. [`Cut::take`] is what a change does, for every client alike. All of
//! it is JSON. A field that a reader does not know is skipped; a choice that is
//! not here comes with another format, named beside [`TALK`].

use std::fmt;

use serde::{Deserialize, Serialize};

use super::BlockKey;

/// The output of the session: a stream.
pub const CONVERSATION: &str = "conversation";
/// How it is written: a [`Cut`], and after it [`Chunk`]s, as JSON.
pub const TALK: &str = "talk/1";
/// The method that says something to the agent. It is asked a [`Tell`] in
/// [`TELL_ARGS`] and answers a [`Told`] in [`TOLD`].
pub const TELL: &str = "tell";
/// How a [`Tell`] is written: JSON.
pub const TELL_ARGS: &str = "agent.tell/1";
/// How a [`Told`] is written: JSON.
pub const TOLD: &str = "agent.told/1";
/// The method that ends what the agent does now. It is asked a [`Stop`] in
/// [`STOP_ARGS`] and answers a [`Stopped`] in [`STOPPED`].
pub const STOP: &str = "stop";
/// How a [`Stop`] is written: JSON.
pub const STOP_ARGS: &str = "agent.stop/1";
/// How a [`Stopped`] is written: JSON.
pub const STOPPED: &str = "agent.stopped/1";
/// The argument of both that names the block the agent runs in.
pub const PANE: &str = "pane";

/// Most entries in a [`Cut`]. The oldest are left out.
pub const MAX_ENTRIES: usize = 200;
/// Most bytes of a [`Cut`], as it is written. The oldest entries are left out.
pub const MAX_CUT_BYTES: usize = 512 * 1024;
/// Most bytes of a [`Chunk`], as it is written: one larger than a client takes
/// at once costs it a new [`Cut`].
pub const MAX_CHUNK_BYTES: usize = 192 * 1024;
/// Most bytes in [`Entry::text`]. The end is left out.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Most bytes in [`Tool::output`]. The beginning is left out.
pub const MAX_OUTPUT_BYTES: usize = 4 * 1024;
/// Most bytes in [`Tool::summary`].
pub const MAX_SUMMARY_BYTES: usize = 512;
/// Most bytes in an id, a name, and each text of a [`State`].
pub const MAX_NAME_BYTES: usize = 256;
/// Most bytes in [`Tell::text`]. A longer one is refused, never cut.
pub const MAX_TELL_BYTES: usize = 64 * 1024;

/// Whether an agent can be talked with here. A session without one is seen in
/// its terminal only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// Why it can't, for a person, when that is so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The methods that can be used, of [`TELL`] and [`STOP`]. Both, where this
    /// is left out. Without them it is only read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can: Option<Vec<String>>,
}

impl Offer {
    /// Whether `method` can be used.
    #[must_use]
    pub fn has(&self, method: &str) -> bool {
        let can = self.can.as_ref();
        can.is_none_or(|can| can.iter().any(|one| one == method))
    }
}

/// All there is of a conversation at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    /// What was said, the oldest first, and then what still waits.
    pub entries: Vec<Entry>,
    /// There was more before the first of them.
    #[serde(default)]
    pub older: bool,
    /// How it is.
    pub state: State,
}

/// What changed since the last one, in this order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// They.
    pub changes: Vec<Change>,
}

/// One change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// An entry, new or in place of the one of that id.
    Put(Entry),
    /// More text at the end of an entry.
    Add(Add),
    /// The entry of this id is gone.
    Drop(String),
    /// There was more before the first entry, or not.
    Older(bool),
    /// How it is now.
    State(State),
}

/// More text at the end of an entry.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Add {
    /// The entry.
    pub id: String,
    /// The text.
    pub text: String,
}

/// One thing that was said or done.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Names it in its conversation. It says nothing to a client.
    pub id: String,
    /// Whose it is.
    pub role: Role,
    /// What it says. Empty for most tools.
    #[serde(default)]
    pub text: String,
    /// Something of it was left out, as it is too long: the end of its text or
    /// the beginning of what its tool gave.
    #[serde(default)]
    pub truncated: bool,
    /// Nothing more of it comes.
    #[serde(rename = "final")]
    pub is_final: bool,
    /// The agent did not take it yet.
    #[serde(default)]
    pub queued: bool,
    /// What a [`Role::Tool`] does. No other has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
}

/// Whose an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Who talks with the agent.
    User,
    /// The agent.
    Assistant,
    /// What the agent thinks, as far as it shows that.
    Thinking,
    /// One use of a tool.
    Tool,
    /// A notice of the program that runs the agent.
    System,
}

/// One use of a tool.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    /// Its name.
    pub name: String,
    /// What it was asked, in one line.
    #[serde(default)]
    pub summary: String,
    /// Where it stands.
    pub status: ToolStatus,
    /// The end of what it gave.
    #[serde(default)]
    pub output: String,
}

/// Where the use of a tool stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    /// It is not over.
    Running,
    /// It did what it was asked.
    Ok,
    /// It did not.
    Error,
}

/// How a conversation is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Whether the agent is reached.
    pub phase: Phase,
    /// Why it is not, for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The agent works now, or one that it started.
    #[serde(default)]
    pub busy: bool,
    /// What the conversation is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The kind of agent that takes the next message, as `build`. Its terminal
    /// may show another one that a person picked there and did not use yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The model that it runs with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Whether the agent is reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Nothing was heard of it yet.
    #[default]
    Joining,
    /// It is, and all of this is as it is there.
    Live,
    /// It is not now, and phux tries again. The entries may be old.
    Away,
    /// It will not be.
    Refused,
}

/// Something to say to the agent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tell {
    /// The block that the agent runs in.
    pub pane: BlockKey,
    /// At most [`MAX_TELL_BYTES`].
    pub text: String,
}

/// The agent has it, or will take it when it can.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// The [`Entry::id`] that it has.
    pub entry: String,
}

/// End what the agent does now, and what those do that it started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    /// The block that the agent runs in.
    pub pane: BlockKey,
}

/// What became of a [`Stop`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    /// False when nothing was done there.
    pub stopped: bool,
}

impl Cut {
    /// Make `change` in it.
    ///
    /// An entry stays where it is when it is put again. One that is new comes
    /// last, and so does one that waited and does not any more; but those that
    /// wait stay behind all others. What is said of an entry that is not there
    /// is of one that was left out, and does nothing.
    pub fn take(&mut self, change: Change) {
        match change {
            Change::Put(entry) => self.put(entry),
            Change::Add(Add { id, text }) => {
                if let Some(entry) = self.entries.iter_mut().rfind(|entry| entry.id == id) {
                    entry.text.push_str(&text);
                }
            }
            Change::Drop(id) => self.entries.retain(|entry| entry.id != id),
            Change::Older(older) => self.older = older,
            Change::State(state) => self.state = state,
        }
    }

    fn put(&mut self, entry: Entry) {
        let had = self.entries.iter_mut().rfind(|had| had.id == entry.id);
        if let Some(had) = had
            && had.queued == entry.queued
        {
            *had = entry;
            return;
        }
        self.entries.retain(|had| had.id != entry.id);
        let waiting = self.entries.iter().rev().take_while(|had| had.queued);
        let behind = if entry.queued { 0 } else { waiting.count() };
        self.entries.insert(self.entries.len() - behind, entry);
    }
}

// What was said is private: of it only the size is printed.

impl fmt::Debug for Add {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Add({}, {} bytes)", self.id, self.text.len())
    }
}

impl fmt::Debug for Tell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tell({}, {} bytes)", self.pane, self.text.len())
    }
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.id)
            .field("role", &self.role)
            .field("bytes", &self.text.len())
            .field("is_final", &self.is_final)
            .field("queued", &self.queued)
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tool")
            .field("name", &self.name)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

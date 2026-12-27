//! The creator `phux.chat`: what people and agents say to each other.
//!
//! A chat is a block. Whoever may see that block reads it, and whoever may
//! type into it writes, so a guest who has nothing but this block has nothing
//! but this chat. It is told things as any block is, by
//! [`TELL`](phux_resource::creator::TELL), and shows the newest of what was
//! said as text, which any client can show.
//!
//! What is said is in a file before anybody hears that it was said. Agents that
//! were added get it as mail from the chat.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod creator;
mod log;
mod page;

use phux_core::block::BlockKey;
use serde::{Deserialize, Serialize};

pub use creator::{Chats, MOST_LETTER_BYTES, Mail, Post, declaration};

/// The creator.
pub const CREATOR: &str = "phux.chat";
/// Its flavor.
pub const CHAT: &str = "chat";
/// How its options are written. There are none yet: `{}`.
pub const OPTIONS: &str = "chat.options/1";
/// The method that reads what was said. It is asked an [`After`] in
/// [`READ_ARGS`] and answers a [`Page`] in [`PAGE`].
pub const READ: &str = "read";
/// How an [`After`] is written: JSON.
pub const READ_ARGS: &str = "chat.read/1";
/// How a [`Page`] is written: JSON.
pub const PAGE: &str = "chat.page/1";
/// The method that adds an agent, a [`Member`] in [`MEMBER`].
pub const ADD: &str = "add";
/// The method that takes one out again, asked the same.
pub const REMOVE: &str = "remove";
/// How a [`Member`] is written: JSON.
pub const MEMBER: &str = "chat.member/1";
/// The event of one more line, a [`Heard`] in [`HEARD`].
pub const SAID: &str = "said";
/// How a [`Heard`] is written: JSON.
pub const HEARD: &str = "chat.heard/1";

/// Which lines to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct After {
    /// Those after this number. Without it, the newest.
    #[serde(default)]
    pub after: Option<u64>,
}

/// Lines of a chat, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// They.
    pub lines: Vec<Line>,
    /// The number of the last line that the chat has. When it is higher than
    /// that of the last in [`Self::lines`], there is more to read after that.
    pub last: u64,
    /// The agents that get what is said.
    pub members: Vec<Member>,
}

/// One thing that happened in a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// Its number. The first is 1, and none is left out.
    pub seq: u64,
    /// When.
    pub at: jiff::Timestamp,
    /// Who, by the name that the server knows them by.
    pub by: String,
    /// What.
    #[serde(flatten)]
    pub what: What,
}

/// Who takes out an agent when it is not on record that whoever added it may
/// type to it.
pub(crate) const NOT_KNOWING: &str = "phux, not knowing who added it,";

impl Line {
    /// How to have an agent back that phux took out by itself, for a person.
    /// Its number is what somebody once wrote, and is no command unless it is
    /// one.
    #[must_use]
    pub fn undone_by(&self, chat: &str) -> Option<String> {
        let What::Removed(Member { at, .. }) = &self.what else {
            return None;
        };
        let number = at.strip_prefix('@')?.parse::<u32>().ok()?;
        let is_ours = self.by == NOT_KNOWING;
        is_ours.then(|| format!("`phux chat add {chat} @{number}` adds it again."))
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// They said this.
    Said(String),
    /// They added an agent.
    Added(Member),
    /// They took one out.
    Removed(Member),
}

/// An agent that gets what is said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// The block it runs in.
    pub block: BlockKey,
    /// What it is called, which is where its mail goes: `@12`.
    pub at: String,
}

/// That there is one more line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    /// Its number.
    pub seq: u64,
    /// Who.
    pub by: String,
}

/// `text` without what acts on a screen, or makes it read as something else.
/// Every line ends in `\n`.
#[must_use]
pub fn plain(text: &str) -> String {
    let lines = text
        .replace("\r\n", "\n")
        .replace(['\u{2028}', '\u{2029}'], "\n");
    lines.chars().filter(|c| !acts(*c)).collect()
}

/// Joiners stay: words and pictures are made with them.
const fn acts(c: char) -> bool {
    if matches!(c, '\n' | '\t') {
        return false;
    }
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
}

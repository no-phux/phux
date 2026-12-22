//! What a person should know about a conversion.

use std::fmt;

use phux_core::block::{Alias, BlockKey, Record, Rows, TabKey};
use phux_core::{Org, SessionKey};
use serde::{Serialize, Serializer};

/// What became of the 1.x records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// What there was.
    pub before: Counts,
    /// What there is.
    pub after: Counts,
    /// Every record that is not simply what it was.
    pub notes: Vec<Note>,
    /// Tabs whose whole name is digits. An old phux may have written them.
    pub numbered_tabs: usize,
    /// Panes that were opened from another. 2.0 keeps such a link only where
    /// one ends with the other.
    pub opened_from: usize,
    /// Blocks opened for somebody else by whoever is named. 1.x kept no more
    /// than that, and 2.0 says it is not known.
    pub on_behalf: usize,
    /// Requests that are remembered as done, without their answers.
    pub requests: usize,
}

/// How many of each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Sessions.
    pub sessions: usize,
    /// Tabs.
    pub tabs: usize,
    /// Blocks of this host: 1.x resources.
    pub blocks: usize,
    /// Spots that show something on another host.
    pub remote: usize,
}

/// One thing that is not what it was. The keys are those of 1.x unless said
/// otherwise, and a tab's is always the new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Note {
    /// The tree of an app is now part of the block that has its picture.
    PartOf {
        /// The tree, whose key is gone.
        tree: Text<BlockKey>,
        /// The block.
        block: Text<BlockKey>,
    },
    /// phux ran this session for an entry in the config, and opens it anew.
    Standing {
        /// Its name.
        session: String,
        /// What was in it. These keys are gone.
        blocks: Vec<Text<BlockKey>>,
    },
    /// It has the name of such an entry and holds something else, so it stays
    /// an ordinary session beside what phux opens.
    NotStanding {
        /// Its name.
        session: String,
    },
    /// Nothing was left in a session that goes when empty.
    EmptySession {
        /// The session, which is gone.
        session: Text<SessionKey>,
    },
    /// Nothing was left to show in a tab.
    EmptyTab {
        /// The tab, which is gone.
        tab: Text<TabKey>,
        /// Its session.
        session: Text<SessionKey>,
    },
    /// It was in more than one spot, and is in the first.
    OnlyFirstSpot {
        /// The block.
        block: Text<BlockKey>,
        /// How many spots it had.
        spots: usize,
    },
    /// It is where the block is that it ends with.
    MovedToParent {
        /// The block.
        block: Text<BlockKey>,
        /// Where it was.
        from: Text<SessionKey>,
        /// Where it is.
        to: Text<SessionKey>,
    },
    /// What it ended with is gone, so it ends by itself.
    OnItsOwn {
        /// The block.
        block: Text<BlockKey>,
    },
    /// A tab had more levels than 2.0 allows. What was deepest is in no tab.
    TooDeep {
        /// The tab.
        tab: Text<TabKey>,
        /// What is in no tab now.
        blocks: Vec<Text<BlockKey>>,
    },
    /// Its name had characters nothing can show, or was blank or too long.
    Renamed {
        /// Whose name.
        record: Text<Record>,
        /// The name now, if it has one.
        name: Option<String>,
    },
    /// Another block has the number it had.
    Renumbered {
        /// The block.
        block: Text<BlockKey>,
        /// Its number before.
        from: u32,
        /// Its number now.
        to: Alias,
    },
    /// Another block is the same conversation, and is the one its agent finds.
    SameConversation {
        /// The block.
        block: Text<BlockKey>,
        /// The other.
        kept_by: Text<BlockKey>,
    },
    /// Only a later 1.x knows what it is. It is kept, and can't be used.
    UnknownKind {
        /// The block.
        block: Text<BlockKey>,
        /// What it was called.
        kind: String,
    },
    /// Only a later 1.x knows how to start it. That is kept.
    UnknownLaunch {
        /// The block.
        block: Text<BlockKey>,
    },
    /// It was started with a `phux` command that 2.0 may not have.
    OldCommand {
        /// The block.
        block: Text<BlockKey>,
        /// The words of the command that name it, and nothing after them.
        command: String,
    },
    /// How to start it takes more than a new block may have. It is kept.
    LargeOptions {
        /// The block.
        block: Text<BlockKey>,
        /// How much.
        bytes: usize,
    },
    /// It shows a pane on another host by a number that may be another pane's
    /// by now. A person has to connect it again.
    Remote {
        /// The block that keeps its spot.
        block: Text<BlockKey>,
        /// The host.
        host: String,
        /// The number there.
        number: u32,
    },
}

/// Something written as its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text<T>(pub T);

impl<T> From<T> for Text<T> {
    fn from(what: T) -> Self {
        Self(what)
    }
}

impl<T: fmt::Display> fmt::Display for Text<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: fmt::Display> Serialize for Text<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl Counts {
    pub(super) fn of(org: &Org) -> Self {
        let groups: Vec<_> = org
            .arrangements()
            .flat_map(|layout| &layout.groups)
            .collect();
        let slots = groups.iter().flat_map(|group| group.tree.leaves());
        let entries = slots.flat_map(phux_core::EntryRef::slot_entries);
        Self {
            sessions: org.sessions().count(),
            tabs: groups.len(),
            blocks: org.resources().count(),
            remote: entries.filter(|entry| entry.resource().is_none()).count(),
        }
    }

    pub(super) fn after(rows: &Rows) -> Self {
        let here = |block: &&_| super::convert::is_here(block);
        let blocks = rows.blocks.iter().filter(here).count();
        Self {
            sessions: rows.sessions.len(),
            tabs: rows.tabs.len(),
            blocks,
            remote: rows.blocks.len() - blocks,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (was, is) = (self.before, self.after);
        writeln!(f, "sessions: {} before, {} now", was.sessions, is.sessions)?;
        writeln!(f, "tabs: {} before, {} now", was.tabs, is.tabs)?;
        writeln!(f, "blocks: {} before, {} now", was.blocks, is.blocks)?;
        writeln!(
            f,
            "on other hosts: {} before, {} now",
            was.remote, is.remote
        )?;
        for (count, what) in [
            (self.numbered_tabs, "tabs are named by a number"),
            (
                self.opened_from,
                "panes no longer say which one they were opened from",
            ),
            (
                self.on_behalf,
                "blocks no longer say for whom they were opened",
            ),
            (self.requests, "requests are remembered as done"),
        ] {
            if count > 0 {
                writeln!(f, "{count} {what}")?;
            }
        }
        self.notes
            .iter()
            .try_for_each(|note| writeln!(f, "- {note}"))
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PartOf { tree, block } => {
                write!(f, "block {tree} is now part of block {block}, the same app")
            }
            Self::Standing { session, blocks } => write!(
                f,
                "session {session:?} and its {} blocks were left out: the config opens it again",
                blocks.len()
            ),
            Self::NotStanding { session } => write!(
                f,
                "session {session:?} has the name of an entry in the config but holds something \
                 else, and stays"
            ),
            Self::EmptySession { session } => {
                write!(f, "session {session} had nothing left in it and is gone")
            }
            Self::EmptyTab { tab, session } => {
                write!(
                    f,
                    "tab {tab} of session {session} had nothing to show and is gone"
                )
            }
            Self::OnlyFirstSpot { block, spots } => {
                write!(f, "block {block} was in {spots} spots and is in the first")
            }
            Self::MovedToParent { block, from, to } => write!(
                f,
                "block {block} moved from session {from} to {to}, where the block it ends with is"
            ),
            Self::OnItsOwn { block } => {
                write!(
                    f,
                    "block {block} ended with one that is gone, and is on its own"
                )
            }
            Self::TooDeep { tab, blocks } => write!(
                f,
                "tab {tab} had too many levels, so {} blocks are in no tab",
                blocks.len()
            ),
            Self::Renamed { record, name } => match name {
                Some(name) => write!(f, "{record} is now called {name:?}"),
                None => write!(f, "{record} has no name now"),
            },
            Self::Renumbered { block, from, to } => {
                write!(
                    f,
                    "block {block} was @{from} and is @{to}: another has that number"
                )
            }
            Self::SameConversation { block, kept_by } => write!(
                f,
                "block {block} is the same conversation as block {kept_by}, which its agent finds"
            ),
            Self::UnknownKind { block, kind } => {
                write!(
                    f,
                    "block {block} is of an unknown kind, {kind:?}, and is kept unused"
                )
            }
            Self::UnknownLaunch { block } => {
                write!(
                    f,
                    "block {block} can't be started: only a later 1.x knows how"
                )
            }
            Self::OldCommand { block, command } => {
                write!(
                    f,
                    "block {block} runs `{command}`, which may not start again"
                )
            }
            Self::LargeOptions { block, bytes } => {
                write!(
                    f,
                    "block {block} takes {bytes} bytes to start, more than a new one may"
                )
            }
            Self::Remote {
                block,
                host,
                number,
            } => write!(
                f,
                "block {block} showed @{number} on {host:?} and has to be connected again"
            ),
        }
    }
}

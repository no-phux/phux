//! One thing that is not what it was.

use std::fmt;

use serde::Serialize;

use crate::migrate::names::{BlockAt, SessionAt, TabAt};

/// One thing that is not what it was. Everything in it is as it was in 1.x,
/// but for the numbers of blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Note {
    /// It was closed and could still be brought back. It still runs.
    Closing {
        /// The block, which is in no tab.
        block: BlockAt,
    },
    /// It shows a pane on another host by a number that may be another pane's
    /// by now.
    Remote {
        /// The block that keeps its spot.
        block: BlockAt,
        /// The host.
        host: String,
        /// The number there.
        number: u32,
    },
    /// It was started with a `phux` command that 2.0 may not have.
    OldCommand {
        /// The block.
        block: BlockAt,
        /// The words of the command that name it, and nothing after them.
        command: String,
    },
    /// Only a later 1.x knows what it is. It is kept, and can't be used.
    UnknownKind {
        /// The block.
        block: BlockAt,
        /// What it was called.
        kind: String,
    },
    /// Only a later 1.x knows how to start it. That is kept.
    UnknownLaunch {
        /// The block.
        block: BlockAt,
    },
    /// How to start it takes more than a new block may have. It is kept.
    LargeOptions {
        /// The block.
        block: BlockAt,
        /// How much.
        bytes: usize,
    },
    /// It has the name of an entry in the config that phux opens a session
    /// for, and stays an ordinary session beside it.
    NotStanding {
        /// The session.
        session: SessionAt,
        /// Whether that is because nothing is in it.
        is_empty: bool,
    },
    /// A row of the store is filed under another key than its record has.
    Misfiled {
        /// `session`, `resource` or `arrangement`.
        table: &'static str,
        /// The key of the row.
        row: String,
        /// The key of its record, which counts, as in 1.x.
        record: String,
        /// Whether another row has a record with that key. The last one
        /// stored is used, as in 1.x.
        is_double: bool,
    },
    /// The tree of an app is now part of the block that has its picture.
    PartOf {
        /// The tree, which is no block of its own any more.
        tree: BlockAt,
        /// The block.
        block: BlockAt,
    },
    /// A tab showed only the tree of an app whose picture is in another.
    JoinedTab {
        /// The tab, which is gone.
        tab: TabAt,
        /// The block that has both.
        block: BlockAt,
    },
    /// phux ran this session for an entry in the config, and opens it anew.
    Standing {
        /// The session, which is gone.
        session: SessionAt,
        /// What was in it, and is gone.
        blocks: Vec<BlockAt>,
    },
    /// Nothing was left in a session that goes when empty.
    EmptySession {
        /// The session, which is gone.
        session: SessionAt,
    },
    /// Nothing was left to show in a tab.
    EmptyTab {
        /// The tab, which is gone.
        tab: TabAt,
    },
    /// It was in more than one spot, and is in the first.
    OnlyFirstSpot {
        /// The block, with the tab it is in.
        block: BlockAt,
        /// The tabs of the other spots.
        others: Vec<TabAt>,
    },
    /// It is where the block is that it ends with, in no tab.
    MovedToParent {
        /// The block.
        block: BlockAt,
        /// Where it is now.
        to: SessionAt,
        /// The block it ends with.
        parent: Option<Box<BlockAt>>,
    },
    /// It was in a tab and has nothing to show there: a job.
    NothingToShow {
        /// The block, which is in no tab.
        block: BlockAt,
    },
    /// What it ended with is gone, so it ends by itself.
    OnItsOwn {
        /// The block.
        block: BlockAt,
    },
    /// A tab had more levels than 2.0 allows. What was deepest is in no tab.
    TooDeep {
        /// The tab.
        tab: TabAt,
        /// What is in no tab now.
        blocks: Vec<BlockAt>,
    },
    /// Its name had characters nothing can show, or was blank or too long.
    RenamedSession {
        /// The session.
        session: SessionAt,
        /// Its name now.
        to: String,
    },
    /// The same for a tab.
    RenamedTab {
        /// The tab.
        tab: TabAt,
        /// Its name now, if it has one.
        to: Option<String>,
    },
    /// The same for a block.
    RenamedBlock {
        /// The block.
        block: BlockAt,
        /// Its name now, if it has one.
        to: Option<String>,
    },
    /// Another block has the number it had.
    Renumbered {
        /// The block, with its number now.
        block: BlockAt,
        /// Its number before.
        from: u32,
    },
    /// Another block is the same conversation, and is the one its agent finds.
    SameConversation {
        /// The block.
        block: BlockAt,
        /// The other.
        kept_by: BlockAt,
    },
}

/// What a person has to do with a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Look at it.
    Look,
    /// Know that it is gone.
    Gone,
    /// Know that it is different.
    Changed,
}

impl Part {
    /// Each with its heading, in the order they are read.
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Look, "Please look at these"),
        (Self::Gone, "No longer there"),
        (Self::Changed, "Changed"),
    ];
}

impl Note {
    /// Where it stands in the report.
    #[must_use]
    pub const fn part(&self) -> Part {
        match self {
            Self::Closing { .. }
            | Self::Remote { .. }
            | Self::OldCommand { .. }
            | Self::UnknownKind { .. }
            | Self::UnknownLaunch { .. }
            | Self::LargeOptions { .. }
            | Self::NotStanding { .. }
            | Self::Misfiled { .. } => Part::Look,
            Self::PartOf { .. }
            | Self::JoinedTab { .. }
            | Self::Standing { .. }
            | Self::EmptySession { .. }
            | Self::EmptyTab { .. } => Part::Gone,
            Self::OnlyFirstSpot { .. }
            | Self::MovedToParent { .. }
            | Self::NothingToShow { .. }
            | Self::OnItsOwn { .. }
            | Self::TooDeep { .. }
            | Self::RenamedSession { .. }
            | Self::RenamedTab { .. }
            | Self::RenamedBlock { .. }
            | Self::Renumbered { .. }
            | Self::SameConversation { .. } => Part::Changed,
        }
    }
}

fn list<T: fmt::Display>(all: &[T]) -> String {
    let all: Vec<_> = all.iter().map(ToString::to_string).collect();
    all.join(", ")
}

fn renamed(f: &mut fmt::Formatter<'_>, what: &dyn fmt::Display, to: Option<&str>) -> fmt::Result {
    match to {
        Some(name) => write!(f, "{what} is now called {name:?}"),
        None => write!(f, "{what} has no name now: nothing in it could be shown"),
    }
}

fn not_standing(f: &mut fmt::Formatter<'_>, session: &SessionAt, is_empty: bool) -> fmt::Result {
    let why = if is_empty {
        "is empty"
    } else {
        "holds something phux did not put there, or not what the entry says now"
    };
    write!(
        f,
        "{session} has the name of an entry in your config but {why}. It stays, and phux opens \
         the entry beside it"
    )
}

fn misfiled(f: &mut fmt::Formatter<'_>, table: &str, is_double: bool) -> fmt::Result {
    write!(f, "a damaged {table} row was filed under a wrong key")?;
    f.write_str(if is_double {
        ", and there are two of it. The last one stored was used, as in 1.x; the other is lost"
    } else {
        ". It was used as it is, as in 1.x"
    })
}

fn moved(
    f: &mut fmt::Formatter<'_>,
    block: &BlockAt,
    to: &SessionAt,
    parent: Option<&BlockAt>,
) -> fmt::Result {
    write!(f, "{block}: it moved to {to}")?;
    if let Some(parent) = parent {
        write!(f, ", because it ends with {}", parent.alone())?;
    }
    f.write_str(". It is in no tab there")
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closing { block } => write!(
                f,
                "{block}: you had closed it and could still undo that. It runs on; close it again \
                 or put it in a tab"
            ),
            Self::Remote {
                block,
                host,
                number,
            } => write!(
                f,
                "{block}: it showed @{number} on {host:?}, which may be another pane by now. \
                 Connect it again"
            ),
            Self::OldCommand { block, command } => write!(
                f,
                "{block}: it was started with `{command}`, which may not work when it is started \
                 again"
            ),
            Self::UnknownKind { block, kind } => write!(
                f,
                "{block}: only a later 1.x knows what a {kind:?} is. It is kept and can't be used"
            ),
            Self::UnknownLaunch { block } => write!(
                f,
                "{block}: only a later 1.x knows how to start it. It can't be started again"
            ),
            Self::LargeOptions { block, bytes } => write!(
                f,
                "{block}: its command and environment take {bytes} bytes, more than a new block \
                 may have. They are kept"
            ),
            Self::NotStanding { session, is_empty } => not_standing(f, session, *is_empty),
            Self::Misfiled {
                table, is_double, ..
            } => misfiled(f, table, *is_double),
            Self::PartOf { tree, block } => write!(
                f,
                "{tree}: it is now part of {}, the same app",
                block.alone()
            ),
            Self::JoinedTab { tab, block } => write!(
                f,
                "{tab}: it showed only the tree of an app that is now part of {block}"
            ),
            Self::Standing { session, blocks } => {
                let blocks: Vec<_> = blocks.iter().map(BlockAt::alone).collect();
                write!(
                    f,
                    "{session} with {}: phux opened it for your config and opens it again",
                    list(&blocks)
                )
            }
            Self::EmptySession { session } => write!(
                f,
                "{session}: it was to end with its last pane, and all it had are in another \
                 session now"
            ),
            Self::EmptyTab { tab } => write!(
                f,
                "{tab}: all it showed is in another tab or session, or can't be shown"
            ),
            Self::OnlyFirstSpot { block, others } => {
                write!(f, "{block}: that is its only spot now, and no longer also ")?;
                write!(f, "{}", list(others))
            }
            Self::MovedToParent { block, to, parent } => moved(f, block, to, parent.as_deref()),
            Self::NothingToShow { block } => write!(
                f,
                "{block}: it is a job with nothing to show, so it is in no tab now"
            ),
            Self::OnItsOwn { block } => write!(
                f,
                "{block}: the pane it was to end with is gone, so it ends by itself"
            ),
            Self::TooDeep { tab, blocks } => {
                let blocks: Vec<_> = blocks.iter().map(BlockAt::alone).collect();
                write!(
                    f,
                    "{tab}: it was split too many times. In no tab now: {}",
                    list(&blocks)
                )
            }
            Self::RenamedSession { session, to } => renamed(f, session, Some(to)),
            Self::RenamedTab { tab, to } => renamed(f, tab, to.as_deref()),
            Self::RenamedBlock { block, to } => renamed(f, block, to.as_deref()),
            Self::Renumbered { block, from } => {
                write!(f, "{block}: it was @{from}, which another pane had too")
            }
            Self::SameConversation { block, kept_by } => write!(
                f,
                "{block}: it is the same conversation as {}, and that is the one its agent goes \
                 on in",
                kept_by.alone()
            ),
        }
    }
}

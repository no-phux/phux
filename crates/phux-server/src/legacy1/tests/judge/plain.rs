//! What a person would say about a server's records, whichever kind they are.

use std::collections::BTreeMap;

use phux_core::Attrs;

use super::Kind;

pub(super) type Key = [u8; 16];

/// One server. `D` is how a divider is written down.
#[derive(Debug)]
pub(super) struct Server<D> {
    pub(super) intake: Key,
    pub(super) sessions: BTreeMap<Key, Session<D>>,
    pub(super) panes: BTreeMap<Key, Pane>,
    /// Things said that no 1.x record says.
    pub(super) guessed: Vec<Kind>,
    /// Closes, stops and debts.
    pub(super) waiting: usize,
}

#[derive(Debug)]
pub(super) struct Session<D> {
    pub(super) name: Name,
    pub(super) ends_when_empty: bool,
    pub(super) awaiting: bool,
    pub(super) attrs: Attrs,
    pub(super) tabs: Vec<Tab<D>>,
    /// Nothing is in it that keeps it, once every pane is where it belongs.
    pub(super) may_be_gone: bool,
}

/// A session's name. 1.x refuses one that can't be read, but a damaged store
/// may have one, and what becomes of it is not written down.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Name {
    Plain(String),
    Unreadable,
}

#[derive(Debug)]
pub(super) struct Tab<D> {
    /// The 1.x group id, or the tab's key.
    pub(super) id: Key,
    pub(super) name: Option<String>,
    pub(super) locked: bool,
    pub(super) area: Area<D>,
}

/// A part of a tab.
#[derive(Debug)]
pub(super) enum Area<D> {
    Spot {
        /// Left to right in the strip.
        strip: Vec<Shown>,
        /// The one an attaching client sees.
        front: usize,
    },
    Cut {
        /// Else one is above the other.
        side_by_side: bool,
        divider: D,
        /// The left or upper part.
        first: Box<Self>,
        second: Box<Self>,
    },
}

/// One thing in a strip.
#[derive(Debug, Clone)]
pub(super) struct Shown {
    pub(super) what: What,
    /// The entry's id, or the block's key.
    pub(super) id: Key,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum What {
    Pane(Key),
    /// A pane of another machine: its name for the machine, and a number.
    Remote(String, u32),
}

impl<D> Area<D> {
    /// Everything in it, first part first.
    pub(super) fn shown(&self) -> Vec<&Shown> {
        match self {
            Self::Spot { strip, .. } => strip.iter().collect(),
            Self::Cut { first, second, .. } => [first.shown(), second.shown()].concat(),
        }
    }
}

/// What kind of program a pane has, as far as both sides can say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Program {
    Shell,
    Command,
    Conversation,
    /// The tree or the picture of an application: two kinds in 1.x, one
    /// creator in the model.
    App,
    Document,
    Job,
    /// The model names a creator 1.x has no kind for.
    Other,
}

#[derive(Debug)]
pub(super) struct Pane {
    pub(super) session: Key,
    pub(super) parent: Option<Key>,
    /// The terminal it can be seen running in: any of these is right.
    pub(super) runs_in: Vec<Option<Key>>,
    pub(super) name: Option<String>,
    pub(super) program: Program,
    /// Its record stays when it exits.
    pub(super) kept: bool,
    pub(super) facts: Facts,
    pub(super) shown: Place,
    pub(super) run: Option<Run>,
}

/// What 1.x core enforces about its kind.
#[derive(Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, each its own rule"
)]
pub(super) struct Facts {
    pub(super) may_be_shown: bool,
    pub(super) needs_parent: bool,
    pub(super) may_have_children: bool,
    pub(super) may_run_again: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// In a tab of its session.
    InTab,
    /// In none: a job has nothing to show.
    NothingToShow,
    /// In none: nobody gave it a place.
    NotPlaced,
    /// In none, for a reason 1.x does not know.
    Otherwise,
}

#[derive(Debug)]
pub(super) struct Run {
    pub(super) number: u64,
    pub(super) state: State,
    /// How it ended: more than one when the documents allow several.
    pub(super) ended: Vec<Ending>,
    /// When it ended, in milliseconds.
    pub(super) at: Option<u64>,
    /// Process id, group, start and boot.
    pub(super) process: Option<(i32, i32, u64, Key)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Starting,
    Running,
    Stopping,
    Lost,
    Ended,
    NeverStarted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ending {
    Code(i32),
    Signal(i32),
    /// Over, and neither a code nor a signal is known.
    Unsaid,
    NobodySaw,
    /// How far the start got, and the error number.
    NeverStarted(String, Option<i32>),
    /// Something 1.x has no word for.
    Other,
}

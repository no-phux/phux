//! A second opinion on how 1.x records are read as a block model.
//!
//! It shares nothing with [`super::super::take`] and was written without
//! reading it, nor the code that translates requests or compares the two. It
//! goes only by what is written down: docs/organization.md of 1.x for what a
//! record means, and the plan for blocks for what each is to become. Both
//! sides are described in the same plain words ([`plain`]) by code that knows
//! one side only ([`old`], [`new`]), and then compared ([`compare`]).
//!
//! # What it says
//!
//! A [`Report`] holds kinds of difference and how many of each. It has no
//! field for a name, a path or a command, so a report about someone's real
//! store can be shown to anyone.

mod cases;
mod compare;
mod damage;
mod histories;
mod limits;
mod memory;
mod new;
mod old;
mod plain;
mod stores;

use std::collections::BTreeMap;
use std::fmt;

use phux_core::Org;
use phux_core::block::Model;

/// What differs. A count of each is all that is ever printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    IntakeSession,
    SessionMissing,
    SessionInvented,
    SessionName,
    SessionLifetime,
    SessionAwaiting,
    SessionAttributes,
    TabMissing,
    TabInvented,
    TabOrder,
    TabName,
    TabLock,
    TabKey,
    SplitShape,
    SplitDirection,
    SplitDivider,
    SpotContents,
    StripOrder,
    StackFront,
    RemoteEntry,
    RemoteKey,
    PaneMissing,
    PaneInvented,
    PaneSession,
    PaneParent,
    PaneRunsIn,
    PaneName,
    PaneProgram,
    PaneEndPolicy,
    PaneFacts,
    PaneShown,
    PaneWhyNotShown,
    RunMissing,
    RunInvented,
    RunNumber,
    RunState,
    RunOutcome,
    RunEndTime,
    RunProcess,
    /// Who started a pane, whose work it does, a creator's own id for it, or
    /// where it runs: said, though 1.x never said it.
    GuessedStarter,
    GuessedRole,
    GuessedId,
    GuessedHome,
    /// A close, a stop or a debt is waiting, which 1.x never stores.
    Waiting,
    /// A record names a pane or a session that 1.x removed.
    NamesGone,
    /// The model kept an answer of its own: 1.x answers retries.
    OwnAnswer,
    /// What 1.x answered is not in the model.
    AnswerMissing,
}

/// How often each kind of difference was found.
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Report(BTreeMap<Kind, usize>);

impl Report {
    fn add(&mut self, kind: Kind) {
        *self.0.entry(kind).or_default() += 1;
    }

    fn unless(&mut self, same: bool, kind: Kind) {
        if !same {
            self.add(kind);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn has(&self, kind: Kind) -> bool {
        self.0.contains_key(&kind)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("no difference");
        }
        for (at, (kind, count)) in self.0.iter().enumerate() {
            let comma = if at == 0 { "" } else { ", " };
            write!(f, "{comma}{kind:?} {count}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Everything about `model` that is not what `org` means.
pub(super) fn judge(org: &Org, model: &Model) -> Report {
    compare::compare(&old::describe(org), &new::describe(model)).0
}

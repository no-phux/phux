//! [`News`]: what a person should hear about.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use phux_core::block::{BlockKey, CloseTarget, Open, Outcome, RunId, RunState};
use phux_core::{OperationId, Stamp};

use super::live::Activity;
use super::port::{BlockRead, Left, LeftWhy};
use super::view::SessionView;

/// Something that happened and nobody here asked for. What to do with it, and
/// whether at all while the block is on screen, is up to each client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// A block asks something new. A question that only changed is not new, and
    /// neither is one that a pane and the session of the agent in it both ask
    /// ([`SessionView::whole_of`]): it is of the first that did.
    Asked {
        /// The block.
        block: BlockKey,
        /// Its run.
        run: Option<RunId>,
        /// The question ([`super::Ask::id`]).
        ask: String,
    },
    /// A block finished what it was asked. Whether this person saw it already
    /// is [`super::Live::finished_unseen`].
    Finished {
        /// The block.
        block: BlockKey,
        /// When.
        at: Stamp,
    },
    /// A block one talks to ended badly, or never started. Its record is
    /// still here.
    Failed {
        /// The block.
        block: BlockKey,
        /// Its run.
        run: RunId,
        /// How it ended, if this build knows.
        outcome: Option<Outcome>,
    },
    /// Nobody holds a block one talks to any more, and it may still run.
    Lost {
        /// The block.
        block: BlockKey,
        /// Its run.
        run: RunId,
    },
    /// A block is gone though nobody closed it: it ended badly, it stopped in
    /// the middle of its work, or its creator took it back.
    Gone(Box<Left>),
    /// A close was given up: what was closing stays.
    Kept {
        /// The close.
        close: OperationId,
        /// What stays.
        target: CloseTarget,
    },
}

/// What tells one piece of news from another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    Asked(BlockKey, Option<RunId>, String),
    Finished(BlockKey, Stamp),
    Failed(BlockKey, RunId),
    Lost(BlockKey, RunId),
    Gone(BlockKey, Stamp),
    Kept(OperationId),
}

impl News {
    fn id(&self) -> Id {
        match self {
            Self::Asked { block, run, ask } => Id::Asked(*block, *run, ask.clone()),
            Self::Finished { block, at } => Id::Finished(*block, *at),
            Self::Failed { block, run, .. } => Id::Failed(*block, *run),
            Self::Lost { block, run } => Id::Lost(*block, *run),
            Self::Gone(left) => Id::Gone(left.block, left.at),
            Self::Kept { close, .. } => Id::Kept(*close),
        }
    }
}

/// What this client has heard, so that it hears nothing twice: not after a
/// gap, not when a server that restarted says it all again, and not from the
/// next session a block is moved to.
#[derive(Debug, Clone, Default)]
pub struct Told {
    all: BTreeSet<Id>,
    /// The same, the oldest first.
    order: VecDeque<Id>,
    /// Questions that another block of the same whole asked as well.
    pairs: BTreeSet<Id>,
}

/// Most news remembered.
const MOST_TOLD: usize = 8192;

/// Most news kept for a client that never asks.
const MOST_NOTED: usize = 1024;

impl Told {
    /// Nothing heard yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What of `notes` is new.
    pub(super) fn hear(&mut self, notes: &mut Notes) -> Vec<News> {
        let mut out = Vec::new();
        for Note { news, known, twins } in notes.0.drain(..) {
            let id = news.id();
            if self.all.insert(id.clone()) {
                self.order.push_back(id.clone());
                if !self.is_twin(id, twins) && !known {
                    out.push(news);
                }
            }
        }
        while self.order.len() > MOST_TOLD {
            if let Some(oldest) = self.order.pop_front() {
                self.all.remove(&oldest);
                self.pairs.remove(&oldest);
            }
        }
        out
    }

    /// Whether one of `twins` was heard, and no other was the same as that.
    fn is_twin(&mut self, id: Id, twins: Vec<Id>) -> bool {
        let mut twins = twins.into_iter();
        let twin = twins.find(|twin| self.all.contains(twin) && !self.pairs.contains(twin));
        let Some(twin) = twin else {
            return false;
        };
        self.pairs.extend([id, twin]);
        true
    }
}

/// What changes brought. Not checked against what was heard before.
#[derive(Debug, Clone, Default)]
pub struct Notes(VecDeque<Note>);

#[derive(Debug, Clone)]
struct Note {
    news: News,
    /// It was so when the session was first read.
    known: bool,
    /// What may be the same question, of another block that is one with this.
    twins: Vec<Id>,
}

/// How things were before: a block as it was, and a close that waited.
#[derive(Debug, Default)]
pub(super) struct Before<'a> {
    pub(super) blocks: BTreeMap<BlockKey, Option<&'a BlockRead>>,
    pub(super) closes: Vec<(OperationId, CloseTarget)>,
    pub(super) left: &'a [Left],
}

impl Notes {
    fn note(&mut self, news: News, known: bool) {
        self.note_one_of(news, known, Vec::new());
    }

    fn note_one_of(&mut self, news: News, known: bool, twins: Vec<Id>) {
        if self.0.len() == MOST_NOTED {
            self.0.pop_front();
        }
        self.0.push_back(Note { news, known, twins });
    }

    /// Note what is new in `view`. `known`: it is only seen for the first
    /// time, and may be old.
    pub(super) fn compare(&mut self, before: &Before<'_>, view: &SessionView, known: bool) {
        for (key, old) in &before.blocks {
            if let Some(new) = view.row(*key) {
                self.asks(*old, new, view, known);
                self.block(*old, new, known);
            }
        }
        for left in view.left() {
            let new = !before.left.iter().any(|old| old.is_same(left));
            let old = before.blocks.get(&left.block).copied().flatten();
            if new && is_news(left, old) {
                self.note(News::Gone(Box::new(left.clone())), known);
            }
        }
        for (close, target) in &before.closes {
            if view.still_has(*target) && view.closes().all(|now| now.close != *close) {
                let (close, target) = (*close, *target);
                self.note(News::Kept { close, target }, known);
            }
        }
    }

    fn asks(&mut self, old: Option<&BlockRead>, new: &BlockRead, view: &SessionView, known: bool) {
        let was_asked =
            |ask: &str| old.is_some_and(|old| old.live.asks.iter().any(|was| was.id == ask));
        let asked = asked(new).filter(|(_, _, ask)| !was_asked(ask));
        for (block, run, ask) in asked {
            let twins = twins(new.block.key, view);
            self.note_one_of(News::Asked { block, run, ask }, known, twins);
        }
    }

    fn block(&mut self, old: Option<&BlockRead>, new: &BlockRead, known: bool) {
        let block = new.block.key;
        let run = new.block.run.as_deref();
        let was = old.and_then(|old| old.live.finished);
        if let Some(at) = new.live.finished.filter(|at| Some(*at) > was) {
            self.note(News::Finished { block, at }, known);
        }
        let Some(run) = run.filter(|_| new.block.facts.converses) else {
            return;
        };
        let was = old.and_then(|old| old.block.run.as_deref());
        let was = was.filter(|was| was.id == run.id).map(|was| was.state);
        let id = run.id;
        match run.state {
            state if was == Some(state) => {}
            RunState::Lost => self.note(News::Lost { block, run: id }, known),
            // Someone asked for that.
            RunState::Ended if was == Some(RunState::Stopping) => {}
            RunState::Ended | RunState::Failed => {
                let outcome = run.outcome.as_ref().and_then(Open::known);
                if !outcome.is_some_and(ended_well) {
                    let (run, outcome) = (id, outcome.cloned());
                    self.note(
                        News::Failed {
                            block,
                            run,
                            outcome,
                        },
                        known,
                    );
                }
            }
            _ => {}
        }
    }
}

/// What a block asks now, with the run that does.
fn asked(row: &BlockRead) -> impl Iterator<Item = (BlockKey, Option<RunId>, String)> + '_ {
    let run = row.block.run.as_deref().map(|run| run.id);
    let asks = row.live.asks.iter();
    asks.map(move |ask| (row.block.key, run, ask.id.clone()))
}

/// What the others ask that are one with this block.
fn twins(block: BlockKey, view: &SessionView) -> Vec<Id> {
    let whole = view.whole_of(block);
    let others = view.blocks().map(|other| other.key);
    let others = others.filter(|other| *other != block && view.whole_of(*other) == whole);
    let others = others.filter_map(|other| view.row(other));
    others
        .flat_map(asked)
        .map(|(block, run, ask)| Id::Asked(block, run, ask))
        .collect()
}

/// Whether a block that left did so without anyone asking.
fn is_news(left: &Left, old: Option<&BlockRead>) -> bool {
    match &left.why {
        Open::Known(LeftWhy::Ended { outcome }) => {
            let stopping = old.and_then(|old| old.block.run.as_deref());
            if stopping.is_some_and(|run| run.state == RunState::Stopping) {
                return false;
            }
            let status = old.and_then(|old| old.live.status.as_ref());
            let busy = status.is_some_and(|s| s.activity == Open::Known(Activity::Working));
            let well = outcome.known().is_some_and(ended_well);
            // A shell someone left is no news, nor an agent that was done.
            !well || (left.converses && busy)
        }
        // A newer server knows more about its reason than this build.
        Open::Known(LeftWhy::Withdrawn) | Open::Unknown(_) => true,
        Open::Known(_) => false,
    }
}

const fn ended_well(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Exited { code: 0 } | Outcome::Finished { ok: true }
    )
}

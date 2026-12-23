//! Requests on their way: which command is out, and what its answer means.

use std::collections::{BTreeSet, VecDeque};

use phux_core::block::{Alias, BlockKey, PlaceAt, RunId, TabKey};
use phux_core::{OperationId, SessionKey, Stamp};
use phux_protocol::ids::{ArrangementKey, ResourceId};
use phux_protocol::wire::frame::{
    ArrangementDoc, ArrangementOwner, ArrangementValue, Command, CommandResult, CommandValue,
    Committed, OrgFilter, OrganizationPage, RecordRevision,
};

use super::answer::{Said, said};
use super::command::{Next, get, list};
use super::edit::Edit;
use super::keys::{block_key, derived, session_key, wire_session};
use super::plan::{Hold, NewPane, Step};
use super::{Compat1, HeldBlock, HeldClose, Send1};
use crate::blocks::outcome::{Closing, Done, Made, NotDone, Outcome, Refused};
use crate::blocks::request::Request;

/// How often a change is made again because someone else was faster.
const MOST_TRIES: u8 = 8;

/// How many receipts are kept for an undo.
const MOST_RECEIPTS: usize = 64;

/// One request that was not answered yet.
#[derive(Debug)]
pub(super) struct Going {
    operation: OperationId,
    steps: VecDeque<Step>,
    sent: Option<Sent>,
    /// How many commands were sent for it.
    count: u32,
    tries: u8,
    done: Done,
    /// Sessions whose change is in the picture already.
    changed: BTreeSet<SessionKey>,
    /// Blocks it made or moved, which may be in no tab yet.
    loose: Vec<BlockKey>,
    /// Something of it was done.
    began: bool,
}

/// A command that is out.
#[derive(Debug, Clone)]
struct Sent {
    /// `None` when it is none, but an answer that is being typed.
    command: Option<Box<Command>>,
    what: What,
}

#[derive(Debug, Clone)]
pub(super) enum What {
    /// The step itself.
    Step(Step),
    /// A new arrangement.
    Saved {
        step: Step,
        session: SessionKey,
        key: ArrangementKey,
        document: ArrangementDoc,
        made: Option<TabKey>,
    },
    /// A read, to do the next step on what is there now.
    Read(Option<OrgFilter>),
    /// An answer that is being typed.
    Typed,
}

/// What an undo needs.
#[derive(Debug, Clone)]
pub(super) struct Receipt {
    pub(super) operation: OperationId,
    /// The command that did it. After a retry it has another id.
    pub(super) command: phux_protocol::ids::OperationId,
    pub(super) revisions: Vec<RecordRevision>,
}

impl Compat1 {
    /// Begin a request.
    pub(super) fn start(&mut self, operation: OperationId, request: &Request) {
        if self.going.iter().any(|going| going.operation == operation) {
            return;
        }
        let mut going = Going::new(operation);
        match self.plan(request) {
            Ok(steps) => going.steps = steps.into(),
            Err(why) => return self.end_with(going, Err(NotDone::Refused(why))),
        }
        self.go_on(going);
    }

    /// Send the next command of a request, or end it.
    fn go_on(&mut self, mut going: Going) {
        while let Some(mut step) = going.steps.pop_front() {
            if let (Step::Lock(tab, _), Some(made)) = (&mut step, going.done.tabs.last()) {
                *tab = *made;
            }
            match self.command(&step, going.next_id()) {
                Ok(Next::Skip) => {}
                Ok(Next::Send(next)) => {
                    let (command, what) = *next;
                    // Read first, and then do it.
                    if matches!((&what, &step), (What::Read(_), Step::Edit(..))) {
                        going.steps.push_front(step);
                    }
                    return self.dispatch(going, command, what);
                }
                Err(why) => return self.fail(going, Some(&step), NotDone::Refused(why)),
            }
        }
        self.finish(going);
    }

    fn dispatch(&mut self, mut going: Going, command: Command, what: What) {
        let command = Box::new(command);
        going.count += 1;
        self.out.push(Send1::Command {
            operation: going.operation,
            command: command.clone(),
        });
        going.sent = Some(Sent {
            command: Some(command),
            what,
        });
        self.going.push(going);
    }

    /// A command was answered.
    pub fn answered(&mut self, operation: OperationId, result: CommandResult) {
        let mut going = self.going.iter();
        let at = going.position(|going| going.operation == operation);
        let Some(at) = at else {
            return;
        };
        let mut going = self.going.remove(at);
        let Some(sent) = going.sent.take() else {
            return;
        };
        match said(result) {
            Said::Done(receipt) => {
                self.keep_receipt(&going, receipt.as_deref());
                self.did(&mut going, sent, receipt.as_deref());
                self.go_on(going);
            }
            Said::Value(value) => {
                self.got(&mut going, sent, *value);
                self.go_on(going);
            }
            Said::Changed(why) => self.redo(going, &sent, why),
            Said::Not(why) => {
                // Without what it reads, a step can't be done either.
                let step = sent.what.step().or_else(|| going.steps.pop_front());
                self.fail(going, step.as_ref(), why);
            }
        }
    }

    /// Someone else was faster: read what is there and do the same on it. A
    /// change that names a revision a person saw is refused instead.
    fn redo(&mut self, mut going: Going, sent: &Sent, why: Box<Refused>) {
        going.tries += 1;
        let step = sent.what.step();
        let read = match (&sent.what, &step) {
            _ if going.tries > MOST_TRIES => None,
            (What::Saved { key, .. }, _) => Some((get(*key), None)),
            (_, Some(Step::Move(_, to))) => {
                let filter = wire_session(*to).map(OrgFilter::Session);
                filter.map(|filter| (list(filter), Some(filter)))
            }
            _ => None,
        };
        let Some((command, filter)) = read else {
            return self.fail(going, step.as_ref(), NotDone::Refused(why));
        };
        going.steps.extend(step);
        going.steps.rotate_right(1);
        self.dispatch(going, command, What::Read(filter));
    }

    /// A value came that was asked for.
    fn got(&mut self, going: &mut Going, sent: Sent, value: CommandValue) {
        match (value, sent.what) {
            (CommandValue::Arrangement(value), What::Read(_)) => self.arrangement(*value),
            (CommandValue::OrganizationPage(page), What::Read(Some(filter))) => {
                self.revisions(&page);
                self.read_sources(going, filter);
            }
            (CommandValue::ResourceId(shown), What::Step(Step::Reopen(which))) => {
                going.began = true;
                self.reopened(which, Some(&shown));
            }
            (_, What::Step(_)) => going.began = true,
            _ => {}
        }
    }

    /// Only the revisions of a page that may be one of several.
    fn revisions(&mut self, page: &OrganizationPage) {
        for new in &page.sessions {
            self.sessions.insert(session_key(new.key), new.clone());
        }
        for new in &page.resources {
            self.resources.insert(block_key(new.key), new.clone());
        }
    }

    /// After the session blocks go to, read those they come from.
    fn read_sources(&self, going: &mut Going, read: OrgFilter) {
        let Some(Step::Move(blocks, to)) = going.steps.front() else {
            return;
        };
        if wire_session(*to).map(OrgFilter::Session) != Some(read) {
            return;
        }
        let from = blocks.iter().filter_map(|block| self.resources.get(block));
        let from = from.map(|old| old.session).next();
        if let Some(from) = from {
            // Its answer comes back here, and then the move is tried again.
            going.steps.push_front(Step::Read(OrgFilter::Session(from)));
        }
    }

    /// A command was carried out.
    fn did(&mut self, going: &mut Going, sent: Sent, receipt: Option<&Committed>) {
        going.began = true;
        if let Some(session) = receipt.and_then(|receipt| receipt.session) {
            going.done.session = Some(session_key(session));
        }
        match sent.what {
            What::Saved {
                session,
                key,
                document,
                made,
                ..
            } => {
                going.done.tabs.extend(made);
                if let (Some(receipt), Some(owner)) = (receipt, wire_session(session)) {
                    let owner = ArrangementOwner::Session(owner);
                    let new = ArrangementValue::new(key, owner, receipt.revision, document);
                    let known = self.arrangements.get(&key);
                    // Read from the server already, it is what that has.
                    if known.is_none_or(|known| known.revision < new.revision) {
                        self.arrangement(new);
                    }
                    going.changed.insert(session);
                }
            }
            What::Step(Step::Move(blocks, _)) => going.loose = blocks,
            What::Step(Step::Create(new)) => Self::created(going, *new, receipt),
            What::Step(Step::Session { .. }) => {
                going.done.blocks.extend(receipt.and_then(made));
            }
            What::Step(Step::Hold(hold)) => self.holding(going, hold),
            What::Step(Step::Reopen(which)) => self.reopened(which, None),
            _ => {}
        }
    }

    fn created(going: &mut Going, new: NewPane, receipt: Option<&Committed>) {
        let Some(made) = receipt.and_then(made) else {
            return;
        };
        going.done.blocks.push(made);
        going.loose.push(made.block);
        let Some(at) = new.then else {
            return;
        };
        let edit = Edit::Place(made.block, at);
        going.steps.push_back(Step::Edit(new.session, edit));
        if new.locked {
            // Which one that is shows when it is made.
            let tab = TabKey::from_bytes([0; 16]);
            going.steps.push_back(Step::Lock(tab, true));
        }
    }

    fn holding(&mut self, going: &mut Going, hold: Hold) {
        let until = Stamp(self.now.0.saturating_add(u64::from(hold.grace_ms)));
        let close = going.operation;
        going.done.closing = Some(Closing { close, until });
        let keys = hold.panes.iter().map(|(key, _)| *key).zip(0..);
        let blocks: Vec<_> = keys
            .map(|(key, number)| HeldBlock {
                key,
                number,
                away: false,
            })
            .collect();
        self.held.push(HeldClose {
            close,
            session: hold.session,
            target: hold.target,
            count: u16::try_from(blocks.len()).unwrap_or(u16::MAX),
            blocks,
            panes: hold.panes.into_iter().map(|(_, pane)| pane).collect(),
            asked: self.now,
            until,
        });
        going.changed.insert(hold.session);
    }

    /// A close was undone. `shown` is one of its panes, when only the server
    /// knows which close it was.
    fn reopened(&mut self, which: Option<OperationId>, shown: Option<&ResourceId>) {
        self.held.retain(|held| {
            let this = which.map_or_else(
                || shown.is_some_and(|pane| held.panes.contains(pane)),
                |close| held.is(close),
            );
            !this
        });
    }

    /// A step was not done.
    fn fail(&mut self, mut going: Going, step: Option<&Step>, why: NotDone) {
        let refused = matches!(why, NotDone::Refused(_));
        // A block that runs is never left where nobody sees it because the
        // place it was to go to is gone.
        if let (true, Some(Step::Edit(session, Edit::Place(block, at)))) = (refused, step)
            && going.loose.contains(block)
        {
            going.steps.clear();
            if !matches!(at, PlaceAt::NewTab { .. }) {
                let at = PlaceAt::NewTab {
                    session: *session,
                    index: None,
                    name: None,
                };
                going
                    .steps
                    .push_back(Step::Edit(*session, Edit::Place(*block, at)));
            }
            return self.go_on(going);
        }
        let result = match why {
            NotDone::Refused(why) if going.began => Err(NotDone::Failed(why)),
            why => Err(why),
        };
        self.end_with(going, result);
    }

    fn finish(&mut self, mut going: Going) {
        let done = std::mem::take(&mut going.done);
        self.end_with(going, Ok(done));
    }

    pub(super) fn end_with(&mut self, going: Going, result: Result<Done, NotDone>) {
        // What it made comes with a later read, so no picture has it yet.
        let new = result.as_ref().is_ok_and(|done| !done.blocks.is_empty());
        let changed = if new { BTreeSet::new() } else { going.changed };
        let operation = going.operation;
        let outcome = Outcome { operation, result };
        self.ended.push((outcome, changed.into_iter().collect()));
    }

    /// 1.x undoes one command. Of several, no undo would be the whole.
    fn keep_receipt(&mut self, going: &Going, receipt: Option<&Committed>) {
        self.receipts.retain(|old| old.operation != going.operation);
        let undoable = receipt.filter(|receipt| !going.began && !receipt.revisions.is_empty());
        if let Some(receipt) = undoable {
            self.receipts.push(Receipt {
                operation: going.operation,
                command: receipt.operation,
                revisions: receipt.revisions.clone(),
            });
            let extra = self.receipts.len().saturating_sub(MOST_RECEIPTS);
            self.receipts.drain(..extra);
        }
    }

    /// The connection is gone. A command that has no id of its own may have
    /// happened, and asking again could do it twice.
    pub(super) fn give_up_what_cannot_be_asked_again(&mut self) {
        let all = std::mem::take(&mut self.going);
        for going in all {
            let safe = going.sent.as_ref().is_some_and(Sent::can_be_asked_again);
            if safe {
                self.going.push(going);
            } else {
                self.end_with(going, Err(NotDone::Unknown));
            }
        }
    }

    pub(super) fn give_up_all(&mut self) {
        for going in std::mem::take(&mut self.going) {
            self.end_with(going, Err(NotDone::Unknown));
        }
    }

    /// Ask again for all that was not answered, each by its own id.
    pub(super) fn ask_again(&mut self) {
        for going in &self.going {
            if let Some(command) = going.sent.as_ref().and_then(|sent| sent.command.clone()) {
                self.out.push(Send1::Command {
                    operation: going.operation,
                    command,
                });
            }
        }
    }
}

impl Going {
    /// An answer that is being typed. It is never sent again.
    pub(super) fn typed(operation: OperationId) -> Self {
        let what = What::Typed;
        let sent = Some(Sent {
            command: None,
            what,
        });
        Self {
            sent,
            ..Self::new(operation)
        }
    }

    pub(super) fn is_typed(&self) -> bool {
        let sent = self.sent.as_ref();
        sent.is_some_and(|sent| matches!(sent.what, What::Typed))
    }

    pub(super) const fn operation(&self) -> OperationId {
        self.operation
    }

    fn new(operation: OperationId) -> Self {
        Self {
            operation,
            steps: VecDeque::new(),
            sent: None,
            count: 0,
            tries: 0,
            done: Done::default(),
            changed: BTreeSet::new(),
            loose: Vec::new(),
            began: false,
        }
    }

    /// The id of its next command: the first has its own, and each after it
    /// one worked out from that.
    fn next_id(&self) -> OperationId {
        if self.count == 0 {
            return self.operation;
        }
        let from = [
            self.operation.as_bytes().as_slice(),
            &self.count.to_be_bytes(),
        ];
        OperationId::from_bytes(derived("command", &from))
    }
}

impl Sent {
    fn can_be_asked_again(&self) -> bool {
        match self.what {
            What::Typed => false,
            What::Read(_) => true,
            _ => (self.command.as_ref()).is_some_and(|command| command.idempotency_key().is_some()),
        }
    }
}

impl What {
    fn step(&self) -> Option<Step> {
        match self {
            Self::Step(step) | Self::Saved { step, .. } => Some(step.clone()),
            Self::Read(_) | Self::Typed => None,
        }
    }
}

fn made(receipt: &Committed) -> Option<Made> {
    let number = receipt.target.as_ref().map(|target| &target.resource);
    let number = match number {
        Some(ResourceId::Local { id }) => *id,
        _ => 0,
    };
    let run = receipt.activation.as_ref().map(|run| run.id);
    let run = run.or_else(|| receipt.target.as_ref().map(|target| target.activation));
    Some(Made {
        block: block_key(receipt.resource?),
        alias: Alias(number),
        run: run.map(|run| RunId(run.get()).max(RunId::FIRST)),
    })
}

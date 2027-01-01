//! What one client may do, asked anew each time and for each block.
//!
//! The owner at this computer may do everything. Anyone else has a grant: the
//! record of a pairing, read once when it said hello. A creator declares what
//! each thing it offers takes, and that is compared here with what the grant
//! gives for the block in question, so nothing here knows what kinds of block
//! there are.
//!
//! What the owner wants to approve each time is refused here, in words that say
//! so. A request then waits for them ([`super::approvals`]).

use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use phux_core::SessionKey;
use phux_core::actor::PrincipalKind;
use phux_core::block::{Block, BlockKey, CloseTarget, Home, Model, Reach, Record};
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::scope::{EffectiveClause, Selector};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use phux_protocol::wire::frame::{ControlClass, ErrorCode};
use phux_resource::creator::Need;

use super::asks::{Answer, not_allowed};
use super::host::Server;
use super::within;
use crate::edge::{No, Viewer};
use crate::policy::{Authority, ConnectionGrant};

/// All that one who only looks may do.
const LOOKS: Verbs = Verbs::of(&[Verb::Inventory, Verb::Observe]);

/// What is asked about.
#[derive(Debug, Clone, Copy)]
pub(super) enum On<'a> {
    /// The machine, or what is not there yet.
    Host,
    Session(SessionKey),
    Block(&'a Block),
    /// A block that is to be there. A right on the one that has its key now is
    /// none on this one.
    New(&'a Block),
}

/// What someone may do there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Allowed {
    verbs: Verbs,
    /// Only once the owner said yes to it.
    held: Verbs,
}

impl Allowed {
    const NOTHING: Self = Self {
        verbs: Verbs::EMPTY,
        held: Verbs::EMPTY,
    };

    pub(super) const fn has(self, verb: Verb) -> bool {
        self.verbs.contains(verb)
    }

    pub(super) const fn is_held(self, verb: Verb) -> bool {
        self.held.contains(verb) && !self.has(verb)
    }

    /// What both allow. The owner is asked where either says so.
    const fn and(self, other: Self) -> Self {
        let verbs = self.verbs.intersect(other.verbs);
        let [one, two] = [self.verbs.union(self.held), other.verbs.union(other.held)];
        Self {
            verbs,
            held: one.intersect(two).without(verbs),
        }
    }

    /// Whether it has all of these, or would once the owner said yes.
    const fn reaches(self, verbs: Verbs) -> bool {
        verbs.without(self.verbs).without(self.held).is_empty()
    }

    /// Refuse who lacks one of these. `what` it is for, in words.
    pub(super) fn check(self, verbs: Verbs, what: &str) -> Result<(), No> {
        let lacks = verbs.without(self.verbs);
        if lacks.is_empty() {
            Ok(())
        } else if lacks.without(self.held).is_empty() {
            Err(not_approved(what))
        } else {
            Err(not_allowed(what))
        }
    }
}

/// Why it is refused, for a program.
pub(super) const NEEDS_APPROVAL: &str = "needs_approval";

pub(super) fn not_approved(what: &str) -> No {
    let why = format!("the owner has to approve that you {what}");
    No::new(ErrorCode::PermissionDenied, NEEDS_APPROVAL, why)
}

/// See the [module](self).
pub(super) struct Rights {
    scope: Rc<Scope>,
    sees_session: Box<dyn Fn(SessionKey) -> bool>,
    sees_block: Box<dyn Fn(&Block) -> bool>,
}

impl fmt::Debug for Rights {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.scope.fmt(f)
    }
}

#[derive(Debug, Clone)]
struct Scope {
    /// What was granted. `None`: everything.
    clauses: Option<Vec<EffectiveClause>>,
    /// What a server that passes it on lets through of that. `None`: all.
    within: Option<Vec<EffectiveClause>>,
    /// The client says that it only looks, whatever it may do.
    only_looks: bool,
    /// The owner has it in their hands, here or on a device of their own.
    /// Nothing is hidden from them.
    is_owners: bool,
    /// The sessions of the blocks that were granted by themselves.
    through: BTreeSet<SessionKey>,
    /// `phux workload grant` can give it more.
    is_enrolled: bool,
}

impl Scope {
    /// What it may do `on` that. With a class, what it may do to content of
    /// that class, which no grant gives that does not name it.
    fn on(&self, on: On<'_>, class: Option<ControlClass>) -> Allowed {
        let may = self.granted(on, class);
        if !self.only_looks {
            return may;
        }
        Allowed {
            verbs: may.verbs.intersect(LOOKS),
            held: may.held.intersect(LOOKS),
        }
    }

    /// The same, if the client did not say that it only looks.
    fn granted(&self, on: On<'_>, class: Option<ControlClass>) -> Allowed {
        let hidden =
            matches!(on, On::Block(block) | On::New(block) if block.reach != Reach::Granted);
        if hidden && !self.is_owners {
            return Allowed::NOTHING;
        }
        let all = Allowed {
            verbs: Verbs::ALL,
            held: Verbs::EMPTY,
        };
        let clauses = self.clauses.as_ref();
        let may = clauses.map_or(all, |clauses| sum(clauses, on, class));
        self.within
            .as_ref()
            .map_or(may, |within| may.and(sum(within, on, class)))
    }

    /// What it may do with the block as it is `now` and could not as it `was`,
    /// or only once the owner said yes. That a connection only looks says
    /// nothing of the next one. A class is granted wherever the block is.
    fn gains(&self, was: &Block, now: &Block) -> Verbs {
        let [was, now] = [was, now].map(|block| self.granted(On::Block(block), None));
        let asked = now.held.without(was.verbs).without(was.held);
        now.verbs.without(was.verbs).union(asked)
    }

    fn sees_session(&self, key: SessionKey) -> bool {
        let may = self.on(On::Session(key), None);
        may.has(Verb::Inventory) || may.has(Verb::Observe) || self.through.contains(&key)
    }

    /// A block's row has what its program says, such as a title or a
    /// question. So it takes what watching it does.
    fn sees_block(&self, block: &Block) -> bool {
        self.on(On::Block(block), None).has(Verb::Observe)
    }

    /// The sessions that [`Self::through`] has to have now.
    fn sessions_of_named(&self, model: &Model) -> BTreeSet<SessionKey> {
        let clauses = self.clauses.iter().flatten();
        let named = clauses.filter_map(|clause| match &clause.ceiling {
            Selector::Resource(key) => model.block(BlockKey::from_bytes(*key.as_bytes())),
            _ => None,
        });
        let seen = named.filter(|block| self.sees_block(block));
        seen.map(|block| block.session).collect()
    }
}

/// What these clauses give there, and with a class to content of that class.
fn sum(clauses: &[EffectiveClause], on: On<'_>, class: Option<ControlClass>) -> Allowed {
    let applies =
        |selector| class.map_or_else(|| covers(selector, on), |class| names(selector, class, on));
    let mut sum = Allowed::NOTHING;
    for clause in clauses {
        if applies(&clause.requested) && applies(&clause.ceiling) {
            sum.verbs = sum.verbs.union(clause.verbs.without(clause.held));
            sum.held = sum.held.union(clause.held);
        }
    }
    sum
}

/// Whether what was granted on `selector` holds for that.
fn covers(selector: &Selector, on: On<'_>) -> bool {
    match (selector, on) {
        (Selector::HostLocal, On::Block(block) | On::New(block)) => {
            matches!(block.home, Home::Here)
        }
        (Selector::Global | Selector::HostLocal, _) => true,
        (Selector::Session(key), On::Session(session)) => key.as_bytes() == session.as_bytes(),
        (Selector::Session(key), On::Block(block) | On::New(block)) => {
            key.as_bytes() == block.session.as_bytes()
        }
        (Selector::Resource(key), On::Block(block)) => key.as_bytes() == block.key.as_bytes(),
        // The others are numbers of a 1.x server, or another host's.
        _ => false,
    }
}

/// Whether `selector` names content of this class, or that very block.
fn names(selector: &Selector, class: ControlClass, on: On<'_>) -> bool {
    match selector {
        Selector::Control(named, None) => *named == class,
        Selector::Resource(_) => covers(selector, on),
        _ => false,
    }
}

/// Whether this gives `create` on that very block and not on where it is.
fn starts(clause: &EffectiveClause, block: BlockKey) -> bool {
    let names_it =
        matches!(&clause.ceiling, Selector::Resource(key) if key.as_bytes() == block.as_bytes());
    names_it && clause.verbs.contains(Verb::Create)
}

/// Whether somebody got this grant to start that very block.
pub(super) fn is_key_to(grant: &ConnectionGrant, block: BlockKey) -> bool {
    match &grant.authority {
        Authority::Owner => false,
        Authority::Scoped { effective, .. } => effective
            .clauses()
            .iter()
            .any(|clause| starts(clause, block)),
    }
}

/// Whether this is the grant of a device the owner paired for themselves.
fn is_owners(grant: &ConnectionGrant, clauses: &[EffectiveClause]) -> bool {
    let is_whole = |clause: &EffectiveClause| {
        clause.verbs == Verbs::ALL
            && clause.held.is_empty()
            && [&clause.requested, &clause.ceiling]
                .into_iter()
                .all(|selector| *selector == Selector::Global)
    };
    matches!(grant.kind(), PrincipalKind::Human)
        && grant.on_behalf_of().is_none()
        && clauses.iter().any(is_whole)
}

impl Rights {
    /// What `grant` gives, on these records.
    pub(super) fn new(grant: &ConnectionGrant, only_looks: bool, model: &Model) -> Self {
        let clauses = match &grant.authority {
            _ if grant.revocation().is_some() => Some(Vec::new()),
            Authority::Owner => None,
            Authority::Scoped { effective, .. } => Some(effective.clauses().to_vec()),
        };
        let is_owners = clauses
            .as_deref()
            .is_none_or(|clauses| is_owners(grant, clauses));
        let mut scope = Scope {
            clauses,
            within: None,
            only_looks,
            is_owners,
            through: BTreeSet::new(),
            is_enrolled: grant.credential_id.is_some(),
        };
        scope.through = scope.sessions_of_named(model);
        Self::of(scope)
    }

    /// Hold it to what a server that passes it on says of it.
    pub(super) fn within(&self, words: &[String]) -> Self {
        Self::of(Scope {
            within: Some(within::read(words)),
            is_owners: false,
            ..(*self.scope).clone()
        })
    }

    fn of(scope: Scope) -> Self {
        let scope = Rc::new(scope);
        let (sessions, blocks) = (scope.clone(), scope.clone());
        Self {
            scope,
            sees_session: Box::new(move |key| sessions.sees_session(key)),
            sees_block: Box::new(move |block| blocks.sees_block(block)),
        }
    }

    /// The records changed. Whether this sees other sessions now.
    pub(super) fn follow(&mut self, model: &Model) -> bool {
        let through = self.scope.sessions_of_named(model);
        if through == self.scope.through {
            return false;
        }
        *self = Self::of(Scope {
            through,
            ..(*self.scope).clone()
        });
        true
    }

    /// The same, as if the owner had approved all that they want to.
    pub(super) fn approved(&self, model: &Model) -> Self {
        let mut scope = (*self.scope).clone();
        let clauses = [&mut scope.clauses, &mut scope.within];
        for clause in clauses.into_iter().flatten().flatten() {
            clause.held = Verbs::EMPTY;
        }
        scope.through = scope.sessions_of_named(model);
        Self::of(scope)
    }

    /// Whether there is anything the owner approves each time.
    pub(super) fn holds(&self) -> bool {
        let clauses = [&self.scope.clauses, &self.scope.within];
        let mut clauses = clauses.into_iter().flatten().flatten();
        clauses.any(|clause| !clause.held.is_empty())
    }

    /// Whether this is who approves it.
    pub(super) fn approves(&self) -> bool {
        self.scope.is_owners && !self.scope.only_looks
    }

    /// Whether a change of the records can't take anything from it.
    pub(super) fn is_owners(&self) -> bool {
        self.scope.is_owners
    }

    /// Whether the owner let it start that very block.
    pub(super) fn is_key_to(&self, block: BlockKey) -> bool {
        let mut clauses = self.scope.clauses.iter().flatten();
        clauses.any(|clause| starts(clause, block))
    }

    /// Whether this is a device from when a pairing gave less.
    pub(super) fn is_an_old_device(&self) -> bool {
        let clauses = self.scope.clauses.as_deref();
        self.scope.within.is_none() && clauses.is_some_and(crate::workload::is_legacy_pairing)
    }

    pub(super) fn on(&self, on: On<'_>) -> Allowed {
        self.scope.on(on, None)
    }

    /// Refuse who lacks what a creator says something takes.
    pub(super) fn check(&self, need: &Need, on: On<'_>, what: &str) -> Result<(), No> {
        self.scope.check(need, on, what)
    }

    /// Whether an answer may be given there. Who has only that one block may type
    /// into it, and is not who a question in it is for.
    pub(super) fn check_answer(&self, need: &Need, on: On<'_>, what: &str) -> Result<(), No> {
        let names_more = |clause: &EffectiveClause| {
            let named = [&clause.requested, &clause.ceiling];
            !named.iter().any(|one| matches!(one, Selector::Resource(_)))
        };
        let mut scope = (*self.scope).clone();
        let clauses = [&mut scope.clauses, &mut scope.within];
        for clauses in clauses.into_iter().flatten() {
            clauses.retain(names_more);
        }
        scope.check(need, on, what)
    }

    /// Whether it may open what takes this, in any session.
    pub(super) fn opens(&self, model: &Model, need: &Need) -> bool {
        let sessions = model.sessions().map(|session| On::Session(session.key));
        let mut places = sessions.chain([On::Host]);
        places.any(|on| self.scope.on(on, need.class).reaches(need.verbs))
    }

    /// What it may do with a record, as core asks.
    pub(super) fn on_record(&self, model: &Model, record: &Record) -> Allowed {
        let on = match record {
            Record::Close(id) => {
                let close = model.closes().find(|close| close.close == *id);
                close.map(|close| match close.target {
                    CloseTarget::Session(key) => Record::Session(key),
                    CloseTarget::Tab(key) => Record::Tab(key),
                    CloseTarget::Block(key) => Record::Block(key),
                })
            }
            _ => None,
        };
        self.on(match on.as_ref().unwrap_or(record) {
            Record::Session(key) => On::Session(*key),
            Record::Tab(key) => model
                .tab(*key)
                .map_or(On::Host, |tab| On::Session(tab.session)),
            Record::Block(key) => model.block(*key).map_or(On::Host, On::Block),
            _ => On::Host,
        })
    }

    /// What it can see.
    pub(super) fn viewer(&self) -> Viewer<'_> {
        if self.scope.is_owners {
            Viewer::owner()
        } else {
            Viewer::only(&*self.sees_session, &*self.sees_block)
        }
    }
}

/// Refuse to take a block where one of these may do more with it, which holds
/// for all but the owner. Else whoever may arrange two sessions could give out
/// more than the owner did, also to themselves.
pub(super) fn may_go<'a>(
    mut guests: impl Iterator<Item = &'a Rights>,
    was: &Block,
    now: &Block,
) -> Result<(), No> {
    let gained = guests.find_map(|one| {
        let gained = one.scope.gains(was, now);
        Verb::ALL.into_iter().find(|verb| gained.contains(*verb))
    });
    let Some(verb) = gained else {
        return Ok(());
    };
    let why = format!(
        "there somebody would have {} on {}, who has not now; ask the owner to move it",
        verb.name(),
        now.key
    );
    Err(No::new(ErrorCode::PermissionDenied, "gives_rights", why))
}

/// The verb that core means.
pub(super) const fn verb(of: phux_core::Verb) -> Verb {
    match of {
        phux_core::Verb::Observe => Verb::Observe,
        phux_core::Verb::Interact => Verb::Input,
        phux_core::Verb::Organize => Verb::Organize,
        phux_core::Verb::Create => Verb::Create,
        phux_core::Verb::Terminate => Verb::Terminate,
    }
}

/// What sending this takes, in words, and of which block. What takes something
/// else for each record, method or view is judged where that is known. Anything
/// new is not for who only looks until it is put here.
const fn takes(message: &FromClient) -> Option<(Verb, &'static str, Option<wire::BlockRef>)> {
    Some(match message {
        FromClient::Hello(_)
        | FromClient::To(_)
        | FromClient::Ping(_)
        | FromClient::Detach(_)
        | FromClient::Apply(_)
        | FromClient::ReceiptRead(_)
        | FromClient::HostRead(_)
        | FromClient::SessionRead(_)
        | FromClient::Resolve(_)
        | FromClient::FlavorsRead(_)
        | FromClient::CreatorsRead(_)
        | FromClient::Subscribe(_)
        | FromClient::ViewOpen(_)
        | FromClient::ViewClose(_)
        | FromClient::ViewUp(_)
        | FromClient::ViewShown(_)
        | FromClient::Input(_)
        | FromClient::Resize(_)
        | FromClient::Showing(_)
        | FromClient::BlockRead(_)
        | FromClient::BlockCall(_)
        | FromClient::DataRead(_)
        | FromClient::DataWrite(_) => return None,
        FromClient::LeaseClaim(ask) => (Verb::Input, "take the keyboard", Some(ask.block)),
        FromClient::AskAnswer(ask) => (Verb::Input, "answer it", Some(ask.block)),
        FromClient::SendInput(ask) => (Verb::Input, "type into it", Some(ask.block)),
        FromClient::SizeClaim(ask) => (Verb::Bind, "say how large it is", Some(ask.block)),
        FromClient::DetachClients(_) => (Verb::Signal, "make other clients leave", None),
        FromClient::Seen(_) => (Verb::Bind, "say what was seen", None),
        _ => (Verb::Bind, "do that", None),
    })
}

impl Server {
    /// Refuse a message to who lacks what sending it takes.
    pub(super) fn may_send(&self, client: u32, message: &FromClient) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let Some((verb, what, block)) = takes(message) else {
            return Ok(());
        };
        let Some(block) = block else {
            return one.rights.check(&Need::of(&[verb]), On::Host, what);
        };
        let block = self.seen_block(one, block)?;
        let (need, on) = (self.takes_in(block.key, verb), On::Block(block));
        if matches!(message, FromClient::AskAnswer(_)) {
            return one.rights.check_answer(&need, on, what);
        }
        one.rights.check(&need, on, what)
    }
}

mod lacking;
mod somewhere;
#[cfg(test)]
pub(super) mod tests;

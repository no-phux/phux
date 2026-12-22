//! The rules a [`Model`]'s records keep, checked the same way when they are
//! loaded and after every change.

use std::collections::BTreeMap;

use thiserror::Error;

use super::ids::Alias;
use super::layout::MAX_LAYOUT_DEPTH;
use super::model::Model;
use super::names::{CreatorName, ExternalId};
use super::party::{ActsFor, Party};
use super::record::{Block, Home};
use super::run::CloseTarget;
use super::session::{Session, Tab};
use super::{HostKey, Open};
use crate::activation::SessionLifetime;
use crate::keys::{BlockKey, OperationId, Revision, RunId, SessionKey, TabKey};
use crate::session::MAX_NAME_BYTES;

/// A record that breaks a rule: the one to repair or set aside.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{record}: {rule}")]
pub struct Broken {
    /// Which record.
    pub record: Record,
    /// The rule it breaks.
    pub rule: Rule,
}

/// Names one stored record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Error)]
pub enum Record {
    /// The host's own row.
    #[error("host")]
    Host,
    /// A session.
    #[error("session {0}")]
    Session(SessionKey),
    /// A tab.
    #[error("tab {0}")]
    Tab(TabKey),
    /// A block.
    #[error("block {0}")]
    Block(BlockKey),
    /// A close that can still be undone.
    #[error("close {0}")]
    Close(OperationId),
    /// A close another host has not confirmed.
    #[error("close owed to host {host} for block {block}")]
    Owed {
        /// The host.
        host: HostKey,
        /// The block.
        block: BlockKey,
    },
    /// A creator's own id.
    #[error("{creator} id {id}")]
    External {
        /// The creator.
        creator: CreatorName,
        /// Its id.
        id: ExternalId,
    },
}

/// A rule a record breaks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
pub enum Rule {
    /// Another record has the same key.
    #[error("is stored twice")]
    StoredTwice,
    /// Revision zero names no committed record.
    #[error("has revision zero")]
    RevisionZero,
    /// A name is blank, too long, or holds a control character.
    #[error("has a name that is blank, over {MAX_NAME_BYTES} bytes or unprintable")]
    BadName,

    /// The host's intake session is missing.
    #[error("intake session {0} is missing")]
    IntakeMissing(SessionKey),
    /// The intake session is ephemeral.
    #[error("is the intake session but ends when empty")]
    IntakeEphemeral,
    /// Another session has the same name.
    #[error("has the name of session {0}")]
    NameTaken(SessionKey),
    /// The session's order names a tab that does not exist or belongs to
    /// another session.
    #[error("orders tab {0}, which is not its own")]
    OrdersOtherTab(TabKey),
    /// The session's order names a tab more than once.
    #[error("orders tab {0} twice")]
    OrdersTabTwice(TabKey),
    /// An ephemeral session holds nothing that keeps it alive.
    #[error("ends when empty, and is empty")]
    EphemeralEmpty,

    /// The tab's or block's session does not exist.
    #[error("belongs to missing session {0}")]
    NoSession(SessionKey),
    /// The tab's session does not order it.
    #[error("is not in its session's order")]
    NotOrdered,
    /// The tab nests too deep.
    #[error("nests past {MAX_LAYOUT_DEPTH} levels")]
    TooDeep,
    /// The tab holds a block that does not exist.
    #[error("holds missing block {0}")]
    HoldsMissing(BlockKey),
    /// The tab holds a block of another session.
    #[error("holds block {0} of another session")]
    HoldsForeign(BlockKey),

    /// The block is in more than one spot.
    #[error("is in more than one spot, first in tab {0}")]
    PlacedTwice(TabKey),
    /// The block is in a tab and also marked as in none.
    #[error("is in tab {0} but marked detached")]
    PlacedAndDetached(TabKey),
    /// The block is in no tab, and nothing says why.
    #[error("has no place and no reason")]
    NoPlace,
    /// The block has nothing to show but is in a tab.
    #[error("cannot be placed but is in tab {0}")]
    NotPlaceable(TabKey),
    /// Another block has the same alias.
    #[error("has the alias of block {0}")]
    AliasTaken(BlockKey),
    /// The block's alias could be given out again.
    #[error("has alias {0}, which is not below the next one")]
    AliasNotSpent(Alias),
    /// The block says it is on another host but names this one.
    #[error("is on this host but recorded as remote")]
    HomeIsHere,
    /// The block exists only bound to another, and is bound to none.
    #[error("must be bound to a block and is not")]
    Unbound,
    /// The block it is bound to does not exist.
    #[error("is bound to missing block {0}")]
    BoundToMissing(BlockKey),
    /// The block it is bound to takes no bound blocks.
    #[error("is bound to block {0}, which takes none")]
    BoundToUnfit(BlockKey),
    /// The block it is bound to is in another session or on another host.
    #[error("is not in the session and on the host of block {0} it is bound to")]
    BoundApart(BlockKey),
    /// The block is bound to itself, through others or not.
    #[error("is bound to itself")]
    BoundLoop,
    /// The block works for itself, through others or not.
    #[error("acts for itself")]
    ActsForLoop,
    /// The creator's own id for the block belongs to another block.
    #[error("has the creator id of block {0}")]
    ExternalTaken(BlockKey),
    /// The creator's own id for the block is not recorded.
    #[error("has a creator id that is not recorded")]
    ExternalNotRecorded,
    /// Run zero names no run.
    #[error("has run zero")]
    RunZero,

    /// The creator id names a block that does not carry it.
    #[error("names block {0}, which does not carry it")]
    ExternalElsewhere(BlockKey),
    /// The close names something that does not exist.
    #[error("closes something that does not exist")]
    ClosesMissing,
    /// The close names the intake session.
    #[error("closes the intake session")]
    ClosesIntake,
    /// A close is owed to this host.
    #[error("is owed to this host itself")]
    OwedHere,
}

impl Model {
    /// Every record that breaks a rule. Empty for a model that keeps them
    /// all, which is every one [`Self::load`] returns.
    #[must_use]
    pub fn check(&self) -> Vec<Broken> {
        let spots = self.spots();
        let mut out = Found::default();
        self.check_host(&mut out);
        for session in self.sessions.values() {
            self.check_session(session, &mut out);
        }
        for tab in self.tabs.values() {
            self.check_tab(tab, &mut out);
        }
        for block in self.blocks.values() {
            let spots = spots.get(&block.key).map_or(&[][..], Vec::as_slice);
            let record = Record::Block(block.key);
            out.all(&record, self.block_rules(block));
            out.all(&record, place_rules(block, spots));
            out.all(&record, self.binding_rules(block));
        }
        self.check_unique(&mut out);
        self.check_closes(&mut out);
        self.check_externals(&mut out);
        out.0
    }

    /// Every spot of every block, by the tab it is in.
    fn spots(&self) -> BTreeMap<BlockKey, Vec<TabKey>> {
        let mut spots: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for tab in self.tabs.values() {
            for block in tab.blocks() {
                spots.entry(block).or_default().push(tab.key);
            }
        }
        spots
    }

    fn check_host(&self, out: &mut Found) {
        match self.session(self.intake) {
            None => out.add(Record::Host, Rule::IntakeMissing(self.intake)),
            Some(session) if session.lifetime == SessionLifetime::Ephemeral => {
                out.add(Record::Session(self.intake), Rule::IntakeEphemeral);
            }
            Some(_) => {}
        }
    }

    fn check_session(&self, session: &Session, out: &mut Found) {
        let record = Record::Session(session.key);
        out.when(
            session.revision == Revision::ZERO,
            &record,
            Rule::RevisionZero,
        );
        out.when(!is_name(&session.name), &record, Rule::BadName);
        // Bound blocks don't count: they are here only while another is.
        let empty = !self.blocks_of(session.key).any(|b| b.bound_to.is_none());
        out.when(
            empty && session.lifetime == SessionLifetime::Ephemeral,
            &record,
            Rule::EphemeralEmpty,
        );
        for (at, key) in session.tabs.iter().enumerate() {
            let own = self.tab(*key).is_some_and(|t| t.session == session.key);
            out.when(!own, &record, Rule::OrdersOtherTab(*key));
            let again = session.tabs[..at].contains(key);
            out.when(again, &record, Rule::OrdersTabTwice(*key));
        }
    }

    fn check_tab(&self, tab: &Tab, out: &mut Found) {
        let record = Record::Tab(tab.key);
        out.when(tab.revision == Revision::ZERO, &record, Rule::RevisionZero);
        let named = tab.name.as_deref().is_none_or(is_name);
        out.when(!named, &record, Rule::BadName);
        let deep = tab.layout.depth() > MAX_LAYOUT_DEPTH;
        out.when(deep, &record, Rule::TooDeep);
        match self.session(tab.session) {
            None => out.add(record.clone(), Rule::NoSession(tab.session)),
            Some(session) => {
                out.when(!session.tabs.contains(&tab.key), &record, Rule::NotOrdered);
            }
        }
        for key in tab.blocks() {
            match self.block(key) {
                None => out.add(record.clone(), Rule::HoldsMissing(key)),
                Some(block) => {
                    let foreign = block.session != tab.session;
                    out.when(foreign, &record, Rule::HoldsForeign(key));
                }
            }
        }
    }

    fn block_rules(&self, block: &Block) -> [Option<Rule>; 8] {
        let external = block.external.as_ref().and_then(|id| {
            let Some(named) = self.external(&block.made_by.creator, id) else {
                return Some(Rule::ExternalNotRecorded);
            };
            (named != block.key).then_some(Rule::ExternalTaken(named))
        });
        [
            (block.revision == Revision::ZERO).then_some(Rule::RevisionZero),
            (!block.name.as_deref().is_none_or(is_name)).then_some(Rule::BadName),
            (self.session(block.session).is_none()).then_some(Rule::NoSession(block.session)),
            (block.alias >= self.next_alias).then_some(Rule::AliasNotSpent(block.alias)),
            (block.home == Home::On(self.host)).then_some(Rule::HomeIsHere),
            (block.run.as_ref().is_some_and(|run| run.id == RunId::ZERO)).then_some(Rule::RunZero),
            self.is_loop(block, |b| self.acts_for_block(b))
                .then_some(Rule::ActsForLoop),
            external,
        ]
    }

    fn binding_rules(&self, block: &Block) -> [Option<Rule>; 4] {
        let Some(key) = block.bound_to else {
            let unbound = block.facts.needs_binding.then_some(Rule::Unbound);
            return [unbound, None, None, None];
        };
        let Some(parent) = self.block(key) else {
            return [Some(Rule::BoundToMissing(key)), None, None, None];
        };
        let together = parent.session == block.session && same_host(&parent.home, &block.home);
        let fit = parent.facts.can_be_bound_to;
        [
            (!together).then_some(Rule::BoundApart(key)),
            (!fit).then_some(Rule::BoundToUnfit(key)),
            self.is_loop(block, |b| b.bound_to)
                .then_some(Rule::BoundLoop),
            None,
        ]
    }

    /// The block of this host `block` acts for.
    fn acts_for_block(&self, block: &Block) -> Option<BlockKey> {
        let Open::Known(ActsFor::One(who)) = &block.acts_for else {
            return None;
        };
        match who.party {
            Open::Known(Party::Block(other)) => self.here(other),
            _ => None,
        }
    }

    /// Whether following `next` from `block` leads back to it.
    fn is_loop(&self, block: &Block, next: impl Fn(&Block) -> Option<BlockKey>) -> bool {
        self.chain(block.key, &next)
            .any(|other| next(other) == Some(block.key))
    }

    /// Names and aliases no two records may share. The later key is the
    /// broken one.
    fn check_unique(&self, out: &mut Found) {
        let mut names = BTreeMap::new();
        for session in self.sessions.values() {
            let first = *names.entry(session.name.as_str()).or_insert(session.key);
            let record = Record::Session(session.key);
            out.when(first != session.key, &record, Rule::NameTaken(first));
        }
        let mut aliases = BTreeMap::new();
        for block in self.blocks.values() {
            let first = *aliases.entry(block.alias).or_insert(block.key);
            let record = Record::Block(block.key);
            out.when(first != block.key, &record, Rule::AliasTaken(first));
        }
    }

    fn check_closes(&self, out: &mut Found) {
        for close in self.closes.values() {
            let record = Record::Close(close.close);
            let exists = match close.target {
                CloseTarget::Block(key) => self.block(key).is_some(),
                CloseTarget::Tab(key) => self.tab(key).is_some(),
                CloseTarget::Session(key) => self.session(key).is_some(),
            };
            out.when(!exists, &record, Rule::ClosesMissing);
            let intake = close.target == CloseTarget::Session(self.intake);
            out.when(intake, &record, Rule::ClosesIntake);
        }
        for owed in self.owed.values() {
            let record = Record::Owed {
                host: owed.host,
                block: owed.block,
            };
            out.when(owed.host == self.host, &record, Rule::OwedHere);
        }
    }

    fn check_externals(&self, out: &mut Found) {
        for ((creator, id), key) in &self.externals {
            let elsewhere = self.block(*key).is_some_and(|block| {
                block.made_by.creator != *creator || block.external.as_ref() != Some(id)
            });
            let record = Record::External {
                creator: creator.clone(),
                id: id.clone(),
            };
            out.when(elsewhere, &record, Rule::ExternalElsewhere(*key));
        }
    }
}

/// One place per block: exactly one spot, or a reason for none.
fn place_rules(block: &Block, spots: &[TabKey]) -> [Option<Rule>; 3] {
    let Some(first) = spots.first() else {
        let lost = block.detached.is_none().then_some(Rule::NoPlace);
        return [lost, None, None];
    };
    [
        (spots.len() > 1).then_some(Rule::PlacedTwice(*first)),
        block
            .detached
            .is_some()
            .then_some(Rule::PlacedAndDetached(*first)),
        (!block.facts.placeable).then_some(Rule::NotPlaceable(*first)),
    ]
}

fn same_host(a: &Home, b: &Home) -> bool {
    match (a, b) {
        (Home::Unmatched { host_name: a, .. }, Home::Unmatched { host_name: b, .. }) => a == b,
        _ => a == b,
    }
}

fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= MAX_NAME_BYTES && !name.chars().any(char::is_control)
}

/// What a check has found so far.
#[derive(Default)]
struct Found(Vec<Broken>);

impl Found {
    fn add(&mut self, record: Record, rule: Rule) {
        self.0.push(Broken { record, rule });
    }

    fn when(&mut self, broken: bool, record: &Record, rule: Rule) {
        if broken {
            self.add(record.clone(), rule);
        }
    }

    fn all(&mut self, record: &Record, rules: impl IntoIterator<Item = Option<Rule>>) {
        for rule in rules.into_iter().flatten() {
            self.add(record.clone(), rule);
        }
    }
}

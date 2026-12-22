//! Checks a [`Model`]'s records against every [`Rule`], the same way when
//! they are loaded and after every change.

use std::collections::{BTreeMap, BTreeSet};

use super::layout::MAX_LAYOUT_DEPTH;
use super::model::{Model, shown_with};
use super::open::Open;
use super::party::{ActsFor, Party};
use super::record::{Block, Home};
use super::rule::{Broken, Record, Rule};
use super::run::CloseTarget;
use super::session::{Session, Tab};
use crate::activation::SessionLifetime;
use crate::keys::{BlockKey, Revision, RunId, TabKey};
use crate::session::MAX_NAME_BYTES;

impl Model {
    /// Every record that breaks a rule. Empty for a model that keeps them
    /// all, which is every one [`Self::load`] returns.
    #[must_use]
    pub fn check(&self) -> Vec<Broken> {
        let spots = self.spots();
        let mut out = Found::default();
        self.check_host(&mut out);
        // Bound blocks don't count: they are here only while another is.
        let unbound = self.blocks().filter(|block| block.bound_to.is_none());
        let kept: BTreeSet<_> = unbound.map(|block| block.session).collect();
        for session in self.sessions.values() {
            self.check_session(session, kept.contains(&session.key), &mut out);
        }
        for tab in self.tabs.values() {
            self.check_tab(tab, &mut out);
        }
        for block in self.blocks.values() {
            let spots = spots.get(&block.key).map_or(&[][..], Vec::as_slice);
            let record = Record::Block(block.key);
            out.all(&record, self.block_rules(block));
            out.all(&record, place_rules(block, spots));
            out.all(&record, self.creator_rules(block));
            out.all(&record, self.binding_rules(block));
        }
        self.check_unique(&mut out);
        self.check_closes(&mut out);
        self.check_externals(&mut out);
        out.0
    }

    /// Every spot of every block, by the tab it is in: the first is the one
    /// its session orders first.
    fn spots(&self) -> BTreeMap<BlockKey, Vec<TabKey>> {
        let mut spots: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let ordered = self.sessions.values().flat_map(|s| &s.tabs);
        let mut seen = BTreeSet::new();
        for tab in ordered.chain(self.tabs.keys()) {
            let tab = self.tab(*tab).filter(|tab| seen.insert(tab.key));
            for (tab, block) in tab
                .into_iter()
                .flat_map(|t| t.blocks().map(move |b| (t, b)))
            {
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

    fn check_session(&self, session: &Session, kept: bool, out: &mut Found) {
        let record = Record::Session(session.key);
        out.when(
            session.revision == Revision::ZERO,
            &record,
            Rule::RevisionZero,
        );
        out.when(!is_name(&session.name), &record, Rule::BadName);
        out.when(
            !kept && session.lifetime == SessionLifetime::Ephemeral,
            &record,
            Rule::EphemeralEmpty,
        );
        let mut seen = BTreeSet::new();
        for key in &session.tabs {
            let own = self.tab(*key).is_some_and(|t| t.session == session.key);
            out.when(!own, &record, Rule::OrdersOtherTab(*key));
            out.when(!seen.insert(key), &record, Rule::OrdersTabTwice(*key));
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
        let run = block.run.as_deref();
        [
            (block.revision == Revision::ZERO).then_some(Rule::RevisionZero),
            (!block.name.as_deref().is_none_or(is_name)).then_some(Rule::BadName),
            (self.session(block.session).is_none()).then_some(Rule::NoSession(block.session)),
            (block.alias >= self.next_alias).then_some(Rule::AliasNotSpent(block.alias)),
            (block.home == Home::On(self.host)).then_some(Rule::HomeIsHere),
            (block.home == Home::Here && block.borrowed).then_some(Rule::BorrowedHere),
            run.is_some_and(|run| run.id == RunId::ZERO)
                .then_some(Rule::RunZero),
            run.is_some_and(|run| !run.agrees())
                .then_some(Rule::RunDisagrees),
        ]
    }

    /// Rules about whom and what a block refers to.
    fn creator_rules(&self, block: &Block) -> [Option<Rule>; 3] {
        [
            self.is_loop(block, |b| self.acts_for_block(b))
                .then_some(Rule::ActsForLoop),
            shown_with(block)
                .filter(|key| !self.can_show(*key, block))
                .map(Rule::ShownNowhere),
            self.external_rule(block),
        ]
    }

    /// Whether `block` may be drawn in the spot of the block `key`.
    fn can_show(&self, key: BlockKey, block: &Block) -> bool {
        self.block(key)
            .is_some_and(|other| other.session == block.session)
            && !self.is_loop(block, shown_with)
    }

    /// A creator's ids are unique among the blocks of this host. Another
    /// host's creators number their own.
    fn external_rule(&self, block: &Block) -> Option<Rule> {
        let id = block.external.as_ref()?;
        if block.home != Home::Here {
            return None;
        }
        let Some(named) = self.external(&block.made_by.creator, id) else {
            return Some(Rule::ExternalNotRecorded);
        };
        (named.block != block.key).then_some(Rule::ExternalTaken(named.block))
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

    /// The block recorded here that `block` acts for.
    pub(super) fn acts_for_block(&self, block: &Block) -> Option<BlockKey> {
        let Open::Known(ActsFor::One(who)) = &block.acts_for else {
            return None;
        };
        match who.party {
            Open::Known(Party::Block(other)) => self.local(other),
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
        for stop in self.stops.values() {
            let record = Record::Stop {
                block: stop.block,
                run: stop.run.id,
            };
            let block = self.block(stop.block);
            let run = block.and_then(|block| block.run.as_ref());
            let still = run.is_some_and(|run| run.id == stop.run.id);
            out.when(still, &record, Rule::StopButHere);
            let over = !stop.run.state.may_be_running();
            out.when(over, &record, Rule::StopOver);
        }
        for owed in self.owed.values() {
            let record = Record::Owed {
                host: owed.host,
                block: owed.block,
            };
            out.when(owed.host == self.host, &record, Rule::OwedHere);
            let home = self.block(owed.block).map(|block| &block.home);
            let still = home == Some(&Home::On(owed.host)) && owed.host != self.host;
            out.when(still, &record, Rule::OwedButHere);
        }
    }

    fn check_externals(&self, out: &mut Found) {
        for external in self.externals.values() {
            let Some(block) = self.block(external.block) else {
                continue;
            };
            let carries = block.home == Home::Here
                && block.made_by.creator == external.creator
                && block.external.as_ref() == Some(&external.id);
            let record = Record::External {
                creator: external.creator.clone(),
                id: external.id.clone(),
            };
            out.when(!carries, &record, Rule::ExternalElsewhere(block.key));
            let closed = external.closed.is_some();
            out.when(closed, &record, Rule::ExternalNotClosed(block.key));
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

pub(super) fn is_name(name: &str) -> bool {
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

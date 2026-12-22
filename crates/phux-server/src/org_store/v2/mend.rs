//! Starting on damaged rows.
//!
//! A row that can't be read, or that breaks a rule, must neither stop the
//! server nor be lost. The original goes to `quarantine` byte for byte, and
//! the model is brought back to its rules with the smallest change: what the
//! row's columns still say stands in for it, and what pointed at something
//! that is gone lets go. Nothing here runs on a healthy store.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    ActsFor, Alias, Block, BlockKey, Broken, Detached, External, Extra, Home, LayoutNode, Model,
    Open, Record, Rows, Rule, RunId, RunState, Session, Stack, Tab, TabKey, Why,
};
use phux_core::{Revision, SessionKey, SessionLifetime, Stamp};
use rusqlite::types::Value;
use rusqlite::{Transaction, params, params_from_iter};

use super::error::Error;
use super::rows::{self, Row, plain_session, whole};
use super::write::{exec, put_next_alias};

/// Rounds of repair before what is still broken is taken out, and as many
/// again before the store gives up. Each round fixes everything it finds, and
/// a fix can uncover at most what it touches.
const ROUNDS: usize = 8;

/// A row that was taken out of its table, or changed, because it could not be
/// used as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetAside {
    /// The table it was in.
    pub table: String,
    /// When.
    pub at: Stamp,
    /// Why.
    pub reason: String,
    /// What it held, unchanged. May hold secrets.
    pub record: Vec<u8>,
}

#[derive(Debug)]
struct Unreadable {
    table: &'static str,
    rowid: i64,
    reason: String,
    /// Whether something stands in for it, under the same key.
    replaced: bool,
}

/// What has been found wrong so far.
#[derive(Debug, Default)]
pub(super) struct Aside {
    /// Each row that could not be read.
    unreadable: Vec<Unreadable>,
    /// Records that only stand in for one.
    stand_ins: BTreeSet<Record>,
    /// Why each readable row was changed or taken out.
    reasons: BTreeMap<Record, Vec<String>>,
}

impl Aside {
    pub(super) fn unreadable(
        &mut self,
        table: &'static str,
        rowid: i64,
        stand_in: Option<Record>,
        reason: String,
    ) {
        self.unreadable.push(Unreadable {
            table,
            rowid,
            reason,
            replaced: stand_in.is_some(),
        });
        self.stand_ins.extend(stand_in);
    }

    fn is_empty(&self) -> bool {
        self.unreadable.is_empty() && self.reasons.is_empty()
    }
}

/// The model `rows` describe, and whether the file had to be changed for it.
pub(super) fn load(
    tx: &Transaction<'_>,
    rows: Rows,
    mut aside: Aside,
    now: Stamp,
) -> Result<(Model, bool), Error> {
    let before = rows.clone();
    let mut mender = Mender {
        rows,
        aside: &mut aside,
        now,
    };
    let model = mender.settle()?;
    if aside.is_empty() {
        return Ok((model, false));
    }
    let after = model.clone().into_rows();
    set_aside(tx, &before, &after, &aside, now)?;
    Ok((model, true))
}

/// Copy every damaged or changed row to `quarantine`, then write what takes
/// its place.
fn set_aside(
    tx: &Transaction<'_>,
    before: &Rows,
    after: &Rows,
    aside: &Aside,
    now: Stamp,
) -> Result<(), Error> {
    for row in &aside.unreadable {
        let (table, rowid) = (row.table, row.rowid);
        let copy = format!(
            "INSERT INTO quarantine (source, key, at, reason, record)
             SELECT '{table}', {}, ?1, ?2, record FROM {table} WHERE rowid = ?3",
            first_key(table),
        );
        exec(
            tx,
            &copy,
            params![whole(now.as_millis()), row.reason, rowid],
        )?;
        // What stands in for it is written over it, so that columns only a
        // newer build knows stay.
        if !row.replaced {
            exec(
                tx,
                &format!("DELETE FROM {table} WHERE rowid = ?1"),
                [rowid],
            )?;
        }
    }
    let writes = Writes { tx, aside, now };
    writes.table(&before.sessions, &after.sessions)?;
    writes.table(&before.tabs, &after.tabs)?;
    writes.table(&before.blocks, &after.blocks)?;
    writes.table(&before.closes, &after.closes)?;
    writes.table(&before.owed, &after.owed)?;
    writes.table(&before.stops, &after.stops)?;
    writes.table(&before.externals, &after.externals)?;
    if before.next_alias != after.next_alias {
        put_next_alias(tx, after.next_alias)?;
    }
    Ok(())
}

fn first_key(table: &str) -> &'static str {
    match table {
        "closes" => "close",
        "owed" | "stops" => "block",
        "externals" => "external",
        _ => "key",
    }
}

struct Writes<'a> {
    tx: &'a Transaction<'a>,
    aside: &'a Aside,
    now: Stamp,
}

impl Writes<'_> {
    /// Bring one table from `before` to `after`.
    fn table<T: Row>(&self, before: &[T], after: &[T]) -> Result<(), Error> {
        let was: BTreeMap<_, _> = before.iter().map(|row| (row.name(), row)).collect();
        let is: BTreeMap<_, _> = after.iter().map(|row| (row.name(), row)).collect();
        let changed = |name: &Record| was.get(name) != is.get(name);
        for (name, row) in was.iter().filter(|(name, _)| changed(name)) {
            let mut keys = row.columns();
            keys.truncate(T::KEYS);
            if !self.aside.stand_ins.contains(name) {
                self.copy::<T>(name, &keys)?;
            }
            if !is.contains_key(name) {
                rows::drop::<T>(self.tx, &keys)?;
            }
        }
        for (name, row) in &is {
            if changed(name) || self.aside.stand_ins.contains(name) {
                rows::put(self.tx, *row)?;
            }
        }
        Ok(())
    }

    fn copy<T: Row>(&self, name: &Record, keys: &[Value]) -> Result<(), Error> {
        // One without a reason of its own changed to mend another.
        let reasons = self.aside.reasons.get(name).map_or_else(
            || "changed with a damaged one".to_owned(),
            |all| all.join("; "),
        );
        let copy = format!(
            "INSERT INTO quarantine (at, reason, source, key, record)
             SELECT ?, ?, '{}', {}, record FROM {} WHERE {}",
            T::TABLE,
            first_key(T::TABLE),
            T::TABLE,
            rows::named::<T>(),
        );
        let mut values = vec![
            Value::Integer(whole(self.now.as_millis())),
            Value::Text(reasons),
        ];
        values.extend_from_slice(keys);
        exec(self.tx, &copy, params_from_iter(values))?;
        Ok(())
    }
}

/// Brings rows back to the rules.
struct Mender<'a> {
    rows: Rows,
    aside: &'a mut Aside,
    now: Stamp,
}

impl Mender<'_> {
    fn settle(&mut self) -> Result<Model, Error> {
        let mut broken = Vec::new();
        for round in 0..2 * ROUNDS {
            broken = match Model::load(self.rows.clone()) {
                Ok(model) => return Ok(model),
                Err(broken) => broken,
            };
            for one in &broken {
                let why = one.rule.to_string();
                let reasons = self.aside.reasons.entry(one.record.clone()).or_default();
                if !reasons.contains(&why) {
                    reasons.push(why);
                }
                if round < ROUNDS {
                    self.fix(one);
                } else {
                    self.take_out(&one.record);
                }
            }
        }
        let all: Vec<_> = broken.iter().map(Broken::to_string).collect();
        Err(Error::Damaged(all.join("; ")))
    }

    fn session(&mut self, key: SessionKey) -> Option<&mut Session> {
        self.rows.sessions.iter_mut().find(|row| row.key == key)
    }

    fn tab(&mut self, key: TabKey) -> Option<&mut Tab> {
        self.rows.tabs.iter_mut().find(|row| row.key == key)
    }

    fn block(&mut self, key: BlockKey) -> Option<&mut Block> {
        self.rows.blocks.iter_mut().find(|row| row.key == key)
    }

    fn fix(&mut self, broken: &Broken) {
        match &broken.record {
            Record::Session(key) => self.fix_session(*key, &broken.rule),
            Record::Tab(key) => self.fix_tab(*key, &broken.rule),
            Record::Block(key) => self.fix_block(*key, &broken.rule),
            Record::External { .. } => self.fix_external(&broken.record, &broken.rule),
            Record::Host => {
                if let Rule::IntakeMissing(key) = broken.rule {
                    self.missing_session(key);
                }
            }
            other => self.take_out(other),
        }
    }

    /// Something is in a session that has no row.
    fn missing_session(&mut self, key: SessionKey) {
        if self.session(key).is_none() {
            self.rows.sessions.push(plain_session(key, self.now));
        }
    }

    fn fix_session(&mut self, key: SessionKey, rule: &Rule) {
        let own = |tab: &&Tab| tab.session == key;
        let own: BTreeSet<_> = self
            .rows
            .tabs
            .iter()
            .filter(own)
            .map(|tab| tab.key)
            .collect();
        let Some(session) = self.session(key) else {
            return;
        };
        match rule {
            Rule::OrdersOtherTab(_) | Rule::OrdersTabTwice(_) => {
                let mut seen = BTreeSet::new();
                session
                    .tabs
                    .retain(|tab| own.contains(tab) && seen.insert(*tab));
            }
            // An empty one is kept: that it should have ended is no reason to
            // lose it now.
            Rule::IntakeEphemeral | Rule::EphemeralEmpty => {
                session.lifetime = SessionLifetime::Persistent;
            }
            Rule::BadName | Rule::NameTaken(_) => session.name = format!("recovered {key}"),
            Rule::RevisionZero => session.revision = Revision::FIRST,
            _ => {}
        }
    }

    fn fix_tab(&mut self, key: TabKey, rule: &Rule) {
        match rule {
            Rule::NoSession(session) => self.missing_session(*session),
            Rule::NotOrdered => {
                let session = self.tab(key).map(|tab| tab.session);
                if let Some(session) = session.and_then(|key| self.session(key))
                    && !session.tabs.contains(&key)
                {
                    session.tabs.push(key);
                }
            }
            Rule::HoldsMissing(block) | Rule::HoldsForeign(block) => self.take_from(key, *block),
            Rule::BadName => {
                if let Some(tab) = self.tab(key) {
                    tab.name = None;
                }
            }
            Rule::RevisionZero => {
                if let Some(tab) = self.tab(key) {
                    tab.revision = Revision::FIRST;
                }
            }
            _ => self.take_out(&Record::Tab(key)),
        }
    }

    /// Take every copy of a block out of a tab, and the tab with it when
    /// nothing is left.
    fn take_from(&mut self, tab: TabKey, block: BlockKey) {
        self.lay_out(tab, |layout| layout.retain(|other| other != block));
    }

    fn lay_out(
        &mut self,
        key: TabKey,
        edit: impl FnOnce(&LayoutNode<Stack>) -> Option<LayoutNode<Stack>>,
    ) {
        let Some(tab) = self.tab(key) else {
            return;
        };
        match edit(&tab.layout) {
            Some(layout) => tab.layout = layout,
            None => self.rows.tabs.retain(|tab| tab.key != key),
        }
    }

    fn fix_block(&mut self, key: BlockKey, rule: &Rule) {
        match rule {
            Rule::NoSession(session) => self.missing_session(*session),
            Rule::AliasNotSpent(_) => {
                let most = self.rows.blocks.iter().map(|block| block.alias.0).max();
                self.rows.next_alias = Alias(most.unwrap_or_default().saturating_add(1));
            }
            Rule::AliasTaken(_) => {
                let next = self.rows.next_alias;
                self.rows.next_alias = Alias(next.0.saturating_add(1));
                self.change(key, |block| block.alias = next);
            }
            Rule::PlacedTwice(first) => self.place_once(key, *first),
            Rule::NotPlaceable(tab) => {
                self.take_from(*tab, key);
                self.detach(key, Why::NoView);
            }
            Rule::NoPlace | Rule::ShownNowhere(_) => self.detach(key, Why::NotPlaced),
            Rule::PlacedAndDetached(_) => self.change(key, |block| block.detached = None),
            Rule::BadName => self.change(key, |block| block.name = None),
            Rule::RevisionZero => self.change(key, |block| block.revision = Revision::FIRST),
            Rule::BorrowedHere => self.change(key, |block| block.borrowed = false),
            Rule::HomeIsHere => self.change(key, |block| block.home = Home::Here),
            Rule::ExternalTaken(_) => self.change(key, |block| block.external = None),
            Rule::ExternalNotRecorded => self.record_external(key),
            Rule::BoundToUnfit(parent) if self.stands_in(*parent) => {
                self.change(*parent, |parent| parent.facts.can_be_bound_to = true);
            }
            Rule::BoundToMissing(_)
            | Rule::BoundToUnfit(_)
            | Rule::BoundApart(_)
            | Rule::BoundLoop
            | Rule::BoundTooDeep => self.change(key, |block| block.bound_to = None),
            Rule::Unbound => self.change(key, |block| block.facts.needs_binding = false),
            Rule::ActsForLoop => self.change(key, |block| block.acts_for = ActsFor::Unknown.into()),
            Rule::RunZero | Rule::RunDisagrees => self.lose_run(key),
            // No rule left is about a block.
            _ => {}
        }
    }

    fn stands_in(&self, key: BlockKey) -> bool {
        self.aside.stand_ins.contains(&Record::Block(key))
    }

    fn change(&mut self, key: BlockKey, change: impl FnOnce(&mut Block)) {
        if let Some(block) = self.block(key) {
            change(block);
        }
    }

    fn detach(&mut self, key: BlockKey, why: Why) {
        let since = self.now;
        self.change(key, |block| {
            let why = Open::Known(why);
            block.detached = Some(Detached { why, since }.into());
        });
    }

    /// Keep the first spot of a block, walking the tab the rule names in
    /// reading order.
    fn place_once(&mut self, key: BlockKey, first: TabKey) {
        let holding = self.rows.tabs.iter().filter(|tab| tab.layout.holds(key));
        let holding: Vec<_> = holding.map(|tab| tab.key).collect();
        for tab in holding.iter().filter(|tab| **tab != first) {
            self.take_from(*tab, key);
        }
        let mut seen = false;
        self.lay_out(first, |layout| {
            layout.filter_map(&mut |stack: &Stack| {
                let mine = stack.blocks().contains(&key);
                // One stack can't hold a block twice.
                if mine && std::mem::replace(&mut seen, true) {
                    let rest: Vec<_> = stack
                        .blocks()
                        .iter()
                        .copied()
                        .filter(|b| *b != key)
                        .collect();
                    return Stack::new(rest, 0).ok();
                }
                Some(stack.clone())
            })
        });
    }

    fn record_external(&mut self, key: BlockKey) {
        let named = self.block(key).and_then(|block| {
            let id = block.external.clone()?;
            Some((block.made_by.creator.clone(), id))
        });
        self.rows
            .externals
            .extend(named.map(|(creator, id)| External {
                creator,
                id,
                block: key,
                closed: None,
                last_run: None,
                last_revision: None,
                extra: Extra::new(),
            }));
    }

    /// A run that contradicts itself may still be going, and nobody here
    /// holds it.
    fn lose_run(&mut self, key: BlockKey) {
        self.change(key, |block| {
            if let Some(run) = &mut block.run {
                run.id = run.id.max(RunId::FIRST);
                run.state = RunState::Lost;
                run.ended = None;
                run.outcome = None;
            }
        });
    }

    fn fix_external(&mut self, record: &Record, rule: &Rule) {
        let at = |row: &External| row.name() == *record;
        match rule {
            Rule::ExternalNotClosed(_) => {
                let row = self.rows.externals.iter_mut().find(|row| at(row));
                if let Some(row) = row {
                    row.closed = None;
                }
            }
            // Its block stands in for one that carried this id.
            Rule::ExternalElsewhere(key) if self.stands_in(*key) => {
                let named = self.rows.externals.iter().find(|row| at(row)).cloned();
                self.change(*key, |block| {
                    let mine = named.filter(|row| row.creator == block.made_by.creator);
                    if let Some(row) = mine
                        && block.external.is_none()
                    {
                        block.external = Some(row.id);
                    }
                });
            }
            _ => self.take_out(record),
        }
    }

    /// Remove a record. What pointed at it is found broken in the next round.
    fn take_out(&mut self, record: &Record) {
        let rows = &mut self.rows;
        match record {
            Record::Session(_) => rows.sessions.retain(|row| row.name() != *record),
            Record::Tab(_) => rows.tabs.retain(|row| row.name() != *record),
            Record::Block(_) => rows.blocks.retain(|row| row.name() != *record),
            Record::Close(_) => rows.closes.retain(|row| row.name() != *record),
            Record::Owed { .. } => rows.owed.retain(|row| row.name() != *record),
            Record::Stop { .. } => rows.stops.retain(|row| row.name() != *record),
            Record::External { .. } => rows.externals.retain(|row| row.name() != *record),
            Record::Host | Record::OtherHost(_) | Record::Receipt(_) => {}
        }
    }
}

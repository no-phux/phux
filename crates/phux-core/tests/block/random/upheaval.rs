//! What a newer build or 1.x left in the store.

use std::collections::BTreeSet;

use phux_core::block::{
    Alias, Attribution, Block, BlockKey, Evidence, Extra, FlavorRef, Home, LayoutNode, Model, Open,
    Party, Reach, Tab, TabKey, Why,
};
use phux_core::{Revision, Stamp};
use serde_json::{Value, json};

use super::machine::Machine;
use super::request::facts;
use super::step::Pick;
use super::store::{Store, Table};

/// How many blocks may be bound in a row, both ends counted.
pub const MOST_BOUND: usize = 64;

/// Where unknown data goes: a table and a path inside the row.
const PLACES: [(Table, &[&str]); 18] = [
    (Table::Block, &[]),
    (Table::Block, &["run"]),
    (Table::Block, &["detached"]),
    (Table::Block, &["facts"]),
    (Table::Block, &["made_by"]),
    (Table::Block, &["started_by"]),
    (Table::Tab, &[]),
    (Table::Tab, &["layout"]),
    (Table::Session, &[]),
    (Table::Session, &["attrs"]),
    (Table::Close, &[]),
    (Table::External, &[]),
    (Table::Owed, &[]),
    (Table::Stop, &[]),
    (Table::Stop, &["run"]),
    // Not a field but a choice.
    (Table::Block, &["acts_for"]),
    // Not data but a demand: only a build that knows it may change the row.
    (Table::Block, &["needs"]),
    (Table::Tab, &["needs"]),
];

fn mark(row: &mut Value, path: &[&str]) {
    match path {
        ["acts_for"] => row["acts_for"] = json!({"committee": {"seats": 3}}),
        ["needs"] => row["needs"] = json!(["zoom/1"]),
        ["layout"] => mark_layout(&mut row["layout"], 1),
        [field] => {
            // Absent, or there is nothing there to add to.
            if row[field].is_object() {
                row[field]["later"] = json!({"n": [1, 2.5]});
            }
        }
        _ => row["later"] = json!({"n": [1, 2.5]}),
    }
}

fn mark_layout(node: &mut Value, n: u32) {
    if node["leaf"].is_object() {
        node["leaf"]["later"] = json!(n);
        return;
    }
    node["split"]["later"] = json!(n);
    mark_layout(&mut node["split"]["first"], 2 * n);
    mark_layout(&mut node["split"]["second"], 2 * n + 1);
}

impl Machine {
    pub fn newer_build(&mut self, what: u8, which: Pick) -> Result<(), String> {
        let (table, path) = PLACES[usize::from(what) % PLACES.len()];
        self.store.edit(table, which.0, |row| mark(row, path));
        self.model = self.store.load()?;
        Ok(())
    }

    /// Add a remote entry of 1.x whose block nobody can name, or mark a
    /// session as one nobody accepted yet.
    pub fn import(&mut self, block: BlockKey, tab: TabKey, into: Option<Pick>, placed: bool) {
        let mut rows = self.model.clone().into_rows();
        let Some(into) = into.and_then(|pick| pick.of(&self.sessions(), &[])) else {
            if let Some(session) = rows.sessions.last_mut() {
                session.awaiting = true;
            }
            self.adopt(rows);
            return;
        };
        let alias = rows.next_alias;
        rows.next_alias = Alias(alias.0 + 1);
        rows.blocks.push(unmatched(block, alias, into, placed));
        if placed {
            rows.tabs.push(Tab {
                key: tab,
                session: into,
                name: None,
                locked: false,
                layout: LayoutNode::Leaf(block.into()),
                needs: BTreeSet::new(),
                revision: Revision::FIRST,
                extra: Extra::new(),
            });
            let session = rows.sessions.iter_mut().find(|row| row.key == into);
            session.unwrap().tabs.push(tab);
        }
        self.aliases.insert(alias, block);
        self.adopt(rows);
    }

    /// Add `keys`, each bound to the one before and the first to a block that
    /// is here, or to none: as many as fit.
    pub fn chain(&mut self, keys: &[BlockKey], under: Option<Pick>) {
        let view = self.view();
        let here = self
            .model
            .blocks()
            .filter(|block| block.home == Home::Here && block.facts.can_be_bound_to);
        let here: Vec<_> = here.map(|block| block.key).collect();
        let under = under.and_then(|pick| pick.of(&here, &[]));
        let above = under.map_or(0, |key| view.parents(key).len());
        let session = under.and_then(|key| self.model.block(key));
        let session = session.map_or_else(|| self.model.intake(), |block| block.session);
        let mut rows = self.model.clone().into_rows();
        let mut parent = under;
        for key in keys.iter().take(MOST_BOUND.saturating_sub(above)) {
            let alias = rows.next_alias;
            rows.next_alias = Alias(alias.0 + 1);
            rows.blocks.push(Block {
                home: Home::Here,
                bound_to: parent,
                facts: facts(0).into(),
                ..unmatched(*key, alias, session, false)
            });
            self.aliases.insert(alias, *key);
            parent = Some(*key);
        }
        self.adopt(rows);
    }

    fn adopt(&mut self, rows: phux_core::block::Rows) {
        self.model = Model::load(rows).expect("what is imported is sound");
        // What the store keeps beside the rows is not in them.
        let old = std::mem::replace(&mut self.store, Store::of(&self.model));
        let beside = old.rows.into_iter();
        let beside = beside.filter(|((table, _), _)| matches!(table, Table::Saved | Table::Gone));
        self.store.rows.extend(beside);
    }
}

pub fn plain_flavor() -> FlavorRef {
    FlavorRef {
        creator: super::machine::CREATORS[0].parse().unwrap(),
        flavor: "plain".parse().unwrap(),
        from: None,
        base: None,
    }
}

fn unmatched(key: BlockKey, alias: Alias, session: phux_core::SessionKey, placed: bool) -> Block {
    let since = Stamp(1);
    let why = Why::NotPlaced.into();
    let detached = phux_core::block::Detached { why, since };
    Block {
        key,
        alias,
        session,
        home: Home::Unmatched {
            host_name: "attic".to_owned(),
            old_id: 7,
        },
        borrowed: false,
        facts: facts(1).into(),
        made_by: plain_flavor().into(),
        name: None,
        tags: BTreeSet::new(),
        notices: Open::default(),
        detached: (!placed).then(|| detached.into()),
        bound_to: None,
        runs_in: None,
        started_by: Attribution {
            party: Party::Unknown.into(),
            evidence: Evidence::Imported.into(),
            label: None,
        }
        .into(),
        acts_for: phux_core::block::ActsFor::Unknown.into(),
        chosen: phux_core::block::Kept::default(),
        reach: Reach::Granted,
        created: since,
        on_end: phux_core::block::OnEnd::Remove,
        run: None,
        external: None,
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    }
}

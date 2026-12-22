//! Whether the model and the 1.x records say the same, as far as both mean
//! the same thing.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{Alias, Block, BlockKey, Kept, Model, Record, Session, Tab, TabKey, Why};
use phux_core::{
    ArrangementOwner, Delta, InstanceId, Org, ResourceKey, Revision, SessionKey, Stamp,
};

use super::Step;
use super::given::{GENERATION, unknown};
use super::take::{Reader, block_key, take};

/// The records `step` changed that are not the same in `model`, which was
/// `before`. What is bound to a block that changed is looked at too: 1.x says
/// nothing about it.
pub(super) fn touched(before: &Model, model: &Model, step: &Step<'_>) -> Vec<Record> {
    let read = Reader { org: step.org };
    let mut differs = Vec::new();
    for delta in &step.transition.deltas {
        let key = match delta {
            Delta::PutResource(old) => old.key,
            Delta::RemoveResource(key) => *key,
            _ => continue,
        };
        for bound in before.with_bound(block_key(key)) {
            let old = ResourceKey::from_bytes(*bound.as_bytes());
            differs.extend(block(model, read, old));
            // One that changed session may be in a tab there.
            let was = before.block(bound).map(|row| row.session);
            let is = read.org.resource(&old).map(|old| read.session_of(old));
            if let Some(is) = is.filter(|_| is != was) {
                differs.extend(session(model, read, is));
                differs.extend(tabs(model, read, is));
            }
        }
    }
    for delta in &step.transition.deltas {
        match delta {
            Delta::PutSession(old) => differs.extend(session(model, read, old.key)),
            Delta::DeleteSession(key) => {
                let gone = model.session(*key).is_none();
                differs.extend((!gone).then_some(Record::Session(*key)));
            }
            Delta::PutResource(old) => differs.extend(block(model, read, old.key)),
            Delta::RemoveResource(key) => {
                let gone = model.block(block_key(*key)).is_none();
                differs.extend((!gone).then_some(Record::Block(block_key(*key))));
            }
            Delta::PutArrangement(old) => {
                if let ArrangementOwner::Session(session) = old.owner {
                    differs.extend(tabs(model, read, session));
                }
            }
            // Its session goes with it.
            Delta::DeleteArrangement(_) => {}
        }
    }
    differs
}

fn session(model: &Model, read: Reader<'_>, key: SessionKey) -> Option<Record> {
    let is = model.session(key).cloned().map(session_said);
    // Its order is compared with its tabs, when they changed.
    let same = is == read.session(key, &[]).map(session_said);
    (!same).then_some(Record::Session(key))
}

fn block(model: &Model, read: Reader<'_>, key: ResourceKey) -> Option<Record> {
    let is = model.block(block_key(key)).cloned();
    let old = read.org.resource(&key).map(|old| read.block(old));
    // A block has a place exactly when a tab has it, and tabs are compared.
    let said = |block: Option<Block>| {
        block.map(block_said).map(|block| Block {
            detached: None,
            ..block
        })
    };
    (said(is) != said(old)).then_some(Record::Block(block_key(key)))
}

fn tabs(model: &Model, read: Reader<'_>, session: SessionKey) -> Vec<Record> {
    let layout = read.layout(session);
    let order: Vec<_> = layout.tabs.iter().map(|tab| tab.key).collect();
    let is = model.session(session);
    let mut differs = Vec::new();
    if is.map_or(&[][..], |is| &is.tabs) != order {
        differs.push(Record::Session(session));
    }
    for tab in layout.tabs {
        let key = tab.key;
        if model.tab(key).cloned().map(tab_said) != Some(tab_said(tab)) {
            differs.push(Record::Tab(key));
        }
    }
    for entry in &layout.remote {
        let is = model.block(entry.0.key).cloned();
        if is.map(block_said) != Some(block_said(entry.block(session))) {
            differs.push(Record::Block(entry.0.key));
        }
    }
    differs
}

/// Every record that is not the same in `model`.
pub(super) fn all(model: &Model, org: &Org) -> Vec<Record> {
    let want = take(org);
    let is = model.clone().into_rows();
    let mut differs = Vec::new();
    let sessions = |rows: Vec<Session>| -> BTreeMap<_, _> {
        let said = |row: Session| (row.key, (row.tabs.clone(), session_said(row)));
        rows.into_iter().map(said).collect()
    };
    let tabs = |rows: Vec<Tab>| -> BTreeMap<TabKey, _> {
        rows.into_iter().map(|t| (t.key, tab_said(t))).collect()
    };
    let blocks = |rows: Vec<Block>| -> BTreeMap<BlockKey, _> {
        rows.into_iter().map(|b| (b.key, block_said(b))).collect()
    };
    let (a, b) = (sessions(is.sessions), sessions(want.sessions));
    differs.extend(unlike(&a, &b).map(Record::Session));
    differs.extend(unlike(&tabs(is.tabs), &tabs(want.tabs)).map(Record::Tab));
    differs.extend(unlike(&blocks(is.blocks), &blocks(want.blocks)).map(Record::Block));
    let left = is.closes.len() + is.owed.len() + is.stops.len() + is.externals.len();
    let other = left > 0 || is.intake != want.intake || is.host != want.host;
    differs.extend(other.then_some(Record::Host));
    differs
}

fn unlike<K: Ord + Copy, V: PartialEq>(
    a: &BTreeMap<K, V>,
    b: &BTreeMap<K, V>,
) -> impl Iterator<Item = K> {
    let keys: BTreeSet<_> = a.keys().chain(b.keys()).copied().collect();
    let unlike = keys.into_iter().filter(|key| a.get(key) != b.get(key));
    unlike.collect::<Vec<_>>().into_iter()
}

// What each record says without what only one side knows. Everything not
// named here is compared, a field added later too.

fn session_said(row: Session) -> Session {
    Session {
        tabs: Vec::new(),
        view: 0,
        // One the model had no place for is made again when it has.
        created: Stamp(0),
        revision: Revision::FIRST,
        ..row
    }
}

fn tab_said(row: Tab) -> Tab {
    Tab {
        revision: Revision::FIRST,
        ..row
    }
}

fn block_said(mut row: Block) -> Block {
    // What a terminal runs may change; what made it does not.
    let command = row.made_by.flavor.as_str() == "command";
    if command && let Ok(shell) = "shell".parse() {
        row.made_by.known.flavor = shell;
    }
    if let Some(run) = &mut row.run {
        run.server = InstanceId::from_bytes([0; 16]);
        run.generation = GENERATION;
        run.started = Stamp(0);
        run.ended = run.ended.map(|_| Stamp(0));
    }
    if let Some(detached) = &mut row.detached {
        detached.why = Why::NotPlaced.into();
        detached.since = Stamp(0);
    }
    Block {
        alias: Alias(0),
        started_by: unknown().into(),
        chosen: Kept::default(),
        created: Stamp(0),
        revision: Revision::FIRST,
        ..row
    }
}

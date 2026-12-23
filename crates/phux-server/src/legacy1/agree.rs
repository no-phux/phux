//! Whether the model and the 1.x records say the same, as far as both mean
//! the same thing.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{Alias, Block, BlockKey, Kept, Model, Record, Session, Tab, TabKey, Why};
use phux_core::{
    ArrangementOwner, Delta, InstanceId, Org, ResourceKey, Revision, SessionKey, Stamp,
};

use super::describe::fields;
use super::given::{GENERATION, unknown};
use super::take::{Reader, block_key, take};
use super::{Differs, Step};

/// The records `step` changed that are not the same in `model`, which was
/// `before`. What is bound to a block that changed is looked at too: 1.x says
/// nothing about it.
pub(super) fn touched(before: &Model, model: &Model, step: &Step<'_>) -> Vec<Differs> {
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
                let is = model.session(*key).cloned();
                differs.extend(unlike(Record::Session(*key), is.as_ref(), None));
            }
            Delta::PutArrangement(old) => {
                if let ArrangementOwner::Session(session) = old.owner {
                    differs.extend(tabs(model, read, session));
                }
            }
            // Blocks are compared above, with what is bound to them, and a
            // layout goes with its session.
            Delta::PutResource(_) | Delta::RemoveResource(_) | Delta::DeleteArrangement(_) => {}
        }
    }
    differs
}

fn session(model: &Model, read: Reader<'_>, key: SessionKey) -> Option<Differs> {
    let is = model.session(key).cloned().map(session_said);
    // Its order is compared with its tabs, when they changed.
    let old = read.session(key, &[]).map(session_said);
    unlike(Record::Session(key), is.as_ref(), old.as_ref())
}

fn block(model: &Model, read: Reader<'_>, key: ResourceKey) -> Option<Differs> {
    let is = model.block(block_key(key)).cloned();
    let old = read.org.resource(&key).map(|old| read.block(old));
    // A block has a place exactly when a tab has it, and tabs are compared.
    let said = |block: Option<Block>| {
        block.map(block_said).map(|block| Block {
            detached: None,
            ..block
        })
    };
    unlike(
        Record::Block(block_key(key)),
        said(is).as_ref(),
        said(old).as_ref(),
    )
}

fn tabs(model: &Model, read: Reader<'_>, session: SessionKey) -> Vec<Differs> {
    let layout = read.layout(session);
    let order: Vec<_> = layout.tabs.iter().map(|tab| tab.key).collect();
    let is = model.session(session);
    let mut differs = Vec::new();
    let is = is.map_or_default(|is| is.tabs.clone());
    differs.extend(unlike(Record::Session(session), Some(&is), Some(&order)));
    for tab in layout.tabs {
        let key = tab.key;
        let is = model.tab(key).cloned().map(tab_said);
        differs.extend(unlike(Record::Tab(key), is.as_ref(), Some(&tab_said(tab))));
    }
    for entry in &layout.remote {
        let is = model.block(entry.0.key).cloned();
        let old = block_said(entry.block(session));
        let record = Record::Block(entry.0.key);
        differs.extend(unlike(record, is.map(block_said).as_ref(), Some(&old)));
    }
    differs
}

/// Every record that is not the same in `model`.
pub(super) fn all(model: &Model, org: &Org) -> Vec<Differs> {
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
    differs.extend(unlikes(
        &sessions(is.sessions),
        &sessions(want.sessions),
        Record::Session,
    ));
    differs.extend(unlikes(&tabs(is.tabs), &tabs(want.tabs), Record::Tab));
    differs.extend(unlikes(
        &blocks(is.blocks),
        &blocks(want.blocks),
        Record::Block,
    ));
    let left = is.closes.len() + is.owed.len() + is.stops.len() + is.externals.len();
    let other = left > 0 || is.intake != want.intake || is.host != want.host;
    let host = Differs {
        record: Record::Host,
        fields: Vec::new(),
    };
    differs.extend(other.then_some(host));
    differs
}

fn unlike<T: PartialEq + serde::Serialize>(
    record: Record,
    model: Option<&T>,
    old: Option<&T>,
) -> Option<Differs> {
    (model != old).then(|| Differs {
        record,
        fields: fields(model, old),
    })
}

fn unlikes<K: Ord + Copy, T: PartialEq + serde::Serialize>(
    model: &BTreeMap<K, T>,
    old: &BTreeMap<K, T>,
    record: impl Fn(K) -> Record,
) -> Vec<Differs> {
    let keys: BTreeSet<_> = model.keys().chain(old.keys()).copied().collect();
    let differs = keys
        .into_iter()
        .map(|key| unlike(record(key), model.get(&key), old.get(&key)));
    differs.flatten().collect()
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
        run.stop = None;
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

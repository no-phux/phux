//! Frozen organization stores: what an already-released server left on disk.
//!
//! The rows are JSON of the format's own types ([`super::v1`]), so renaming a
//! field or a variant there changes this file. Each fixture is loaded and
//! written into a new store, which must then hold what the fixture holds; the
//! newest fixture byte for byte. `phux_frozen::sqlite` says how to freeze a change.

use std::collections::BTreeSet;
use std::error::Error;

use phux_core::{Delta, ExecState, ResourceKey, ResourceKind};
use phux_frozen::fields;
use phux_frozen::sqlite::{Fixture, Store, dump};

use super::record_fields::record_fields;
use super::v1::{RevisionPin, Undo};
use super::*;

type Outcome = Result<(), Box<dyn Error>>;

/// The row [`UnreadableReceipt`] exists for: an operation this image lacks.
const NEWER_RECEIPT: UnreadableReceipt = UnreadableReceipt {
    operation: OperationId::from_bytes([
        15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 0, 201,
    ]),
    at: Stamp(1_793_470_087_500),
};
/// A removed resource, and when it went.
const REMOVED: (ResourceKey, Stamp) = (
    ResourceKey::from_bytes([
        34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 0, 99,
    ]),
    Stamp(1_793_470_088_000),
);

/// Load `fixture`, check it is whole, and return what this image writes for
/// the same organization.
fn rewritten(fixture: &Fixture) -> Result<String, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let (old, new) = (dir.path().join("old"), dir.path().join("new"));
    fixture.restore(&old)?;
    let stored = SqliteOrgStore::open(&old)?
        .load()?
        .ok_or("nothing stored")?;
    assert_eq!(stored.unreadable_receipts, [NEWER_RECEIPT]);
    let journal_seq = stored.journal_seq;
    // Refuses records that do not form a valid organization.
    let org = stored.restore(InstanceId::from_bytes([1; 16]))?;

    let mut store = SqliteOrgStore::open(&new)?;
    store.import(&org)?;
    let removal = Transition {
        deltas: vec![Delta::RemoveResource(REMOVED.0)],
        ..Transition::default()
    };
    store.commit(&removal, journal_seq, REMOVED.1)?;
    drop(store);
    copy_newer_receipt(&old, &new)?;
    dump(&new)
}

/// The one row no image can write back: it stays as the newer one left it.
fn copy_newer_receipt(from: &Path, to: &Path) -> Outcome {
    let key = NEWER_RECEIPT.operation;
    let text: String = Connection::open(from)?.query_row(
        "SELECT receipt FROM receipts WHERE operation = ?1",
        [key.as_bytes().as_slice()],
        |row| row.get(0),
    )?;
    Connection::open(to)?.execute(
        "INSERT INTO receipts VALUES (?1, ?2, ?3)",
        rusqlite::params![
            key.as_bytes().as_slice(),
            i64::try_from(NEWER_RECEIPT.at.as_millis())?,
            text
        ],
    )?;
    Ok(())
}

#[test]
fn every_released_store_shape_loads_unchanged() -> Outcome {
    let format = Store::new("org-store");
    let mut newest = String::new();
    for fixture in format.fixtures()? {
        newest = rewritten(&fixture)?;
        format.keeps(&fixture, &newest)?;
    }
    // Nothing writes `migrations` yet.
    format.is_newest(&newest, &["migrations"])
}

#[test]
fn the_newest_store_fills_every_stored_field() -> Outcome {
    let mut types = record_fields("sessions.record", "resources.record", "arrangements.record");
    types.extend([
        fields!(
            "receipts.receipt",
            v1::Receipt {
                operation,
                actor,
                op,
                at,
                reply,
                undo
            }
        ),
        fields!("receipts.receipt.undo", Undo { inverse, pins }),
        fields!(
            "receipts.receipt.undo.pins",
            RevisionPin { record, revision }
        ),
    ]);
    Store::new("org-store").fills(&types, &[])
}

/// The shapes a refactor is likeliest to lose, by name: without these the
/// fixture would prove less than it seems to.
#[test]
fn the_newest_store_holds_every_awkward_shape() -> Outcome {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    let newest = Store::new("org-store").fixtures()?.pop().ok_or("none")?;
    newest.restore(&path)?;
    let stored = SqliteOrgStore::open(&path)?
        .load()?
        .ok_or("nothing stored")?;

    let kinds: BTreeSet<_> = stored.resources.iter().map(|r| r.kind.as_str()).collect();
    assert_eq!(kinds, successors(None, kind_after, ResourceKind::as_str));
    let states: BTreeSet<_> = stored
        .resources
        .iter()
        .filter_map(|r| Some(r.activation.as_ref()?.state.as_str()))
        .collect();
    assert_eq!(states, successors(None, state_after, ExecState::as_str));

    let groups: Vec<_> = stored.arrangements.iter().flat_map(|a| &a.groups).collect();
    let named = |name: &str| groups.iter().any(|g| g.name.as_deref() == Some(name));
    assert!(named("1") && named("2"), "tabs named by number");
    assert!(groups.iter().any(|g| g.name.is_none()), "an unnamed tab");
    assert!(groups.iter().any(|g| g.locked), "a locked tab");
    let slots: Vec<_> = groups.iter().flat_map(|g| g.tree.leaves()).collect();
    assert!(slots.iter().any(|s| !s.tabs.is_empty()), "a stack");
    let entries: Vec<_> = slots.iter().flat_map(|s| s.slot_entries()).collect();
    let remote = |e: &&&phux_core::EntryRef| e.resource().is_none();
    assert!(entries.iter().any(|e| remote(&e)), "a remote entry");
    let placed: Vec<_> = entries.iter().filter_map(|e| e.resource()).collect();
    let once: BTreeSet<_> = placed.iter().copied().collect();
    assert!(once.len() < placed.len(), "a pane in two places");
    let detached = |r: &Resource| r.kind == ResourceKind::Terminal && !once.contains(&r.key);
    assert!(stored.resources.iter().any(detached), "a detached pane");

    let session_of = |key| {
        stored
            .resources
            .iter()
            .find(|r| r.key == key)
            .map(|r| r.session)
    };
    let stray = |r: &Resource| {
        r.provenance
            .parent
            .is_some_and(|parent| session_of(parent) != Some(r.session))
    };
    assert!(
        stored.resources.iter().any(stray),
        "a child away from its parent"
    );
    let bare = |s: &Session| s.members.is_empty() && s.arrangement.is_none();
    assert!(stored.sessions.iter().any(bare), "an empty session");
    Ok(())
}

/// Every value `next` reaches from `from`, named.
fn successors<T: Copy>(
    from: Option<T>,
    next: fn(Option<T>) -> Option<T>,
    name: fn(T) -> &'static str,
) -> BTreeSet<&'static str> {
    std::iter::successors(next(from), |at| next(Some(*at)))
        .map(name)
        .collect()
}

/// Exhaustive, so a new kind does not compile until it is listed, and then
/// fails until a fixture holds one.
const fn kind_after(kind: Option<ResourceKind>) -> Option<ResourceKind> {
    match kind {
        None => Some(ResourceKind::Terminal),
        Some(ResourceKind::Terminal) => Some(ResourceKind::AgentSession),
        Some(ResourceKind::AgentSession) => Some(ResourceKind::AccessibilityTree),
        Some(ResourceKind::AccessibilityTree) => Some(ResourceKind::PixelSurface),
        Some(ResourceKind::PixelSurface) => Some(ResourceKind::Document),
        Some(ResourceKind::Document) => Some(ResourceKind::Process),
        Some(ResourceKind::Process) => None,
    }
}

/// As [`kind_after`], for execution states.
const fn state_after(state: Option<ExecState>) -> Option<ExecState> {
    match state {
        None => Some(ExecState::Starting),
        Some(ExecState::Starting) => Some(ExecState::Running),
        Some(ExecState::Running) => Some(ExecState::Stopping),
        Some(ExecState::Stopping) => Some(ExecState::Completed),
        Some(ExecState::Completed) => Some(ExecState::Failed),
        Some(ExecState::Failed) => Some(ExecState::Lost),
        Some(ExecState::Lost) => Some(ExecState::Abandoned),
        Some(ExecState::Abandoned) => None,
    }
}

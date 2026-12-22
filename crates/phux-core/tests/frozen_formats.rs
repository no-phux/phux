//! Formats this crate owns that outlive the image that wrote them. See
//! `phux_frozen` for what a check proves.

#![allow(clippy::expect_used, reason = "integration tests")]

use std::collections::BTreeSet;

use phux_core::Op;

/// `receipts.receipt` in the organization store. Every `Op` variant, because
/// the store loads every row at startup and one it cannot decode stops the
/// server: a renamed variant must fail here, not on the first start after a
/// release. [`every_op_is_frozen`] holds the list to that. Sessions, resources, and arrangements use the same types as
/// `upgrade-blob` in `phux-server`, which freezes them.
#[test]
fn org_receipts() {
    phux_frozen::json::<Vec<phux_core::Receipt>>("org-receipts").check();
}

/// The newest receipts fixture has a row for every stored operation, so an
/// operation added without one fails here.
#[test]
fn every_op_is_frozen() {
    let format = phux_frozen::json::<Vec<phux_core::Receipt>>("org-receipts");
    let fixtures = format.fixtures();
    let (name, bytes) = fixtures.last().expect("a fixture");
    let rows: Vec<phux_core::Receipt> = serde_json::from_slice(bytes).expect("receipts");
    let frozen: BTreeSet<u8> = rows.iter().map(|row| ordinal(&row.op)).collect();
    let missing: Vec<u8> = (0..OPS).filter(|n| !frozen.contains(n)).collect();
    assert!(
        missing.is_empty(),
        "{name} has no row for {missing:?} in `ordinal`"
    );
}

/// How many operations [`ordinal`] numbers.
const OPS: u8 = 22;

/// Exhaustive, so a new operation fails to compile until it has a number.
const fn ordinal(op: &Op) -> u8 {
    match op {
        Op::SessionCreate { .. } => 0,
        Op::SessionEnsure { .. } => 1,
        Op::SessionRename { .. } => 2,
        Op::SessionSetProject { .. } => 3,
        Op::SessionSetLifetime { .. } => 4,
        Op::SessionDelete { .. } => 5,
        Op::SessionKill { .. } => 6,
        Op::ResourceCreate { .. } => 7,
        Op::ResourceMove { .. } => 8,
        Op::ResourceMoveMany { .. } => 9,
        Op::InboxResolve { .. } => 10,
        Op::OrganizationUndo { .. } => 11,
        Op::ResourceRename { .. } => 12,
        Op::ResourceTerminate { .. } => 13,
        Op::ResourceRemove { .. } => 14,
        Op::ResourceRelaunch { .. } => 15,
        Op::ArrangementReplace { .. } => 16,
        Op::ArrangementLock { .. } => 17,
        Op::ActivationStarted { .. } => 18,
        Op::ActivationEnded { .. } => 19,
        Op::ActivationLost { .. } => 20,
        Op::ResourceLaunchReported { .. } => 21,
    }
}

/// A pane's saved launch, including an OSC 7577 record. The token is not a field.
#[test]
fn terminal_launch() {
    phux_frozen::json::<phux_core::TerminalLaunch>("terminal-launch").check();
}

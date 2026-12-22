//! Formats this crate owns that outlive the image that wrote them. See
//! `phux_frozen` for what a check proves.

#![allow(clippy::expect_used, reason = "integration tests")]

use phux_core::{LaunchMode, NewResource, Op, Receipt, Reply, TerminateMode};

/// `receipts.receipt` in the organization store. The server starts without a
/// row it cannot decode, but then refuses a retry of that operation, so a
/// rename must fail here. [`every_receipt_shape_is_frozen`] says what the
/// samples cover. Sessions, resources, and arrangements use the same types as
/// `upgrade-blob` in `phux-server`, which freezes them.
#[test]
fn org_receipts() {
    phux_frozen::json::<Vec<Receipt>>("org-receipts").check();
}

/// Names an enum's variants once, for both an exhaustive match and the list
/// it is checked against: a new variant does not compile until it is named,
/// and then fails until a fixture holds it.
macro_rules! variants {
    ($name:ident, $all:ident, $of:ident: $($variant:ident)+) => {
        const $all: &[&str] = &[$(concat!(stringify!($of), "::", stringify!($variant))),+];
        const fn $name(value: &$of) -> &'static str {
            match value {
                $($of::$variant { .. } => concat!(stringify!($of), "::", stringify!($variant)),)+
            }
        }
    };
}

variants!(op, OPS, Op:
    SessionCreate SessionEnsure SessionRename SessionSetProject SessionSetLifetime
    SessionDelete SessionKill ResourceCreate ResourceMove ResourceMoveMany InboxResolve
    OrganizationUndo ResourceRename ResourceTerminate ResourceRemove ResourceRelaunch
    ArrangementReplace ArrangementLock ActivationStarted ActivationEnded ActivationLost
    ResourceLaunchReported);
variants!(reply, REPLIES, Reply: Ok Ensured Accepted);
variants!(terminate_mode, TERMINATE_MODES, TerminateMode: Graceful Force);
variants!(launch_mode, LAUNCH_MODES, LaunchMode: Immediate Deferred);

/// Optional values the server writes as `null`, not left out.
const NULLS: &[&str] = &[
    "no resource",
    "no session",
    "no project",
    "no resource name",
    "no new name",
    "no launch",
    "no parent",
    "no revision",
];

/// The newest receipts fixture holds every operation, reply and mode, and
/// each optional value both filled ([`org_receipts`] checks that) and `null`.
#[test]
fn every_receipt_shape_is_frozen() {
    let fixtures = phux_frozen::json::<Vec<Receipt>>("org-receipts").fixtures();
    let (name, bytes) = fixtures.last().expect("a fixture");
    let rows: Vec<Receipt> = serde_json::from_slice(bytes).expect("receipts");
    let seen: Vec<&str> = rows.iter().flat_map(shapes).collect();
    let missing: Vec<&str> = [OPS, REPLIES, TERMINATE_MODES, LAUNCH_MODES, NULLS]
        .concat()
        .into_iter()
        .filter(|shape| !seen.contains(shape))
        .collect();
    assert!(missing.is_empty(), "{name} holds no {missing:?}");
}

fn shapes(receipt: &Receipt) -> Vec<&'static str> {
    let mut shapes = vec![op(&receipt.op), reply(&receipt.reply)];
    if matches!(receipt.reply, Reply::Ok { revision: None, .. }) {
        shapes.push("no revision");
    }
    match &receipt.op {
        Op::SessionCreate { resource, .. } | Op::SessionEnsure { resource, .. } => match resource {
            Some(resource) => shapes.extend(resource_shapes(resource)),
            None => shapes.push("no resource"),
        },
        Op::ResourceCreate {
            session, resource, ..
        } => {
            shapes.extend(resource_shapes(resource));
            shapes.extend(session.is_none().then_some("no session"));
        }
        Op::SessionSetProject { project: None, .. } => shapes.push("no project"),
        Op::ResourceRename { name: None, .. } => shapes.push("no new name"),
        Op::ResourceTerminate { mode, .. } => shapes.push(terminate_mode(mode)),
        _ => {}
    }
    shapes
}

fn resource_shapes(resource: &NewResource) -> Vec<&'static str> {
    let nulls = [
        (resource.name.is_none(), "no resource name"),
        (resource.launch.is_none(), "no launch"),
        (resource.parent.is_none(), "no parent"),
    ];
    let nulls = nulls.iter().filter(|(null, _)| *null);
    nulls
        .map(|(_, shape)| *shape)
        .chain([launch_mode(&resource.launch_mode)])
        .collect()
}

/// A pane's saved launch, including an OSC 7577 record. The token is not a field.
#[test]
fn terminal_launch() {
    phux_frozen::json::<phux_core::TerminalLaunch>("terminal-launch").check();
}

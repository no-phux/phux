//! The process's declared attach intent: `--viewer` or `--take`,
//! set once by the CLI and read by every `ATTACH`, so reconnects and switches
//! keep it.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use phux_protocol::caps::ServerFeature;
use phux_protocol::wire::frame::{FrameKind, RolePolicy, Scope, VIEW_SIZE_LOCK_KEY};

use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// The declared role as its wire byte. `0` is `{ PRIMARY, NEVER }`, the
/// default, which sends no field at all.
static ATTACH_ROLE: AtomicU8 = AtomicU8::new(0);

/// Declare the role every later `ATTACH` from this process carries.
pub fn set_attach_role(policy: RolePolicy) {
    ATTACH_ROLE.store(policy.to_u8(), Ordering::Relaxed);
}

/// The declared role, for a client other than this one to attach with.
#[must_use]
pub fn attach_role() -> RolePolicy {
    RolePolicy::from_u8(ATTACH_ROLE.load(Ordering::Relaxed))
}

/// Validate before committing work without consuming a one-shot takeover.
pub(super) fn check_attach_role(conn: &Connection) -> Result<(), AttachError> {
    let policy = RolePolicy::from_u8(ATTACH_ROLE.load(Ordering::Relaxed));
    role_field(policy, advertises_roles(conn)).map(|_| ())
}

/// Whether this process holds the view size lock: `--lock-size`,
/// `defaults.lock-size`, or the palette's live switch.
static SIZE_LOCK: AtomicBool = AtomicBool::new(false);

/// Declare whether this process holds the view size lock. The server ends
/// the lock with each attachment, so every later `ATTACH` re-claims it.
pub fn set_size_lock(locked: bool) {
    SIZE_LOCK.store(locked, Ordering::Relaxed);
}

/// Whether this process holds the view size lock.
#[must_use]
pub fn size_locked() -> bool {
    SIZE_LOCK.load(Ordering::Relaxed)
}

/// The `SET_METADATA` claiming or releasing the sender's size lock.
pub(super) fn size_lock_frame(request_id: u32, locked: bool) -> FrameKind {
    FrameKind::SetMetadata {
        request_id,
        scope: Scope::Global,
        key: VIEW_SIZE_LOCK_KEY.to_owned(),
        value: if locked {
            b"true".to_vec()
        } else {
            b"false".to_vec()
        },
    }
}

/// The `role_policy` for an `ATTACH` on `conn`: `None` by default (byte
/// identical to pre-role frames). A declared role against a server that would
/// ignore it is refused rather than silently widened.
pub(super) fn attach_role_for(conn: &Connection) -> Result<Option<RolePolicy>, AttachError> {
    let policy = RolePolicy::from_u8(ATTACH_ROLE.load(Ordering::Relaxed));
    let field = role_field(policy, advertises_roles(conn))?;
    // A takeover is one deliberate act: a reconnect or a session switch later
    // must not seize again, so it is consumed by this attach.
    if policy.takes_over() {
        set_attach_role(RolePolicy::PRIMARY);
    }
    Ok(field)
}

/// The role a per-pane attach declares: a viewer stays a viewer on every pane
/// it opens.
pub(super) fn pane_attach_role() -> Option<RolePolicy> {
    let policy = RolePolicy::from_u8(ATTACH_ROLE.load(Ordering::Relaxed));
    policy.is_viewer().then_some(policy)
}

fn advertises_roles(conn: &Connection) -> bool {
    conn.negotiated_bootstrap().is_some_and(|negotiated| {
        negotiated
            .server_features
            .contains(ServerFeature::AttachRoles)
    })
}

fn role_field(policy: RolePolicy, honored: bool) -> Result<Option<RolePolicy>, AttachError> {
    if policy == RolePolicy::PRIMARY {
        return Ok(None);
    }
    if honored {
        return Ok(Some(policy));
    }
    Err(AttachError::Refused(
        "this server predates attach roles (ATTACH_ROLES): --viewer and --take need a newer \
         server; attach without them, or upgrade the server"
            .to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_sends_no_field_and_a_declared_role_needs_the_bit() {
        assert!(matches!(role_field(RolePolicy::PRIMARY, false), Ok(None)));
        assert!(matches!(
            role_field(RolePolicy::VIEWER, true),
            Ok(Some(RolePolicy::VIEWER))
        ));
        assert!(matches!(
            role_field(RolePolicy::TAKEOVER, false),
            Err(AttachError::Refused(_))
        ));
    }
}

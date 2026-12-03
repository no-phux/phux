//! Which change-feed rows one admitted principal may see.
//!
//! #3146's `collect` reads the journal with no scope filter and copies
//! `actor_credential` through. This is the filter it must run before a row
//! leaves the hub. `joined` governs a full join only; an explicit share
//! credential is not narrowed by it.

use phux_config::JoinedAccess;
use phux_protocol::share::{SharePath, ShareScope};

use super::access::grant_scope;
use super::ops::Response;
use super::{Effective, Principal, ShareView};

/// One journal row plus the share database it was read from.
///
/// #3146's `ShareChange` has no folder name. `collect` knows which database
/// it read; that name is `share` here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangeRow {
    pub(crate) share: String,
    pub(crate) path: String,
    pub(crate) actor_credential: String,
}

/// The principal admitted on this request, and the scopes just computed for it.
pub(crate) struct ChangePrincipal {
    id: String,
    scopes: Vec<ShareScope>,
    /// Folder `joined` settings for a full join. `None` for a share credential:
    /// `joined` does not govern an explicit grant.
    joined: Option<Vec<(String, JoinedAccess)>>,
}

impl ChangePrincipal {
    /// A principal the journal can filter with. `joined` is `None` for an
    /// explicit share credential and `Some` for a full join.
    pub(crate) fn admitted(
        id: impl Into<String>,
        scopes: Vec<ShareScope>,
        joined: Option<Vec<(String, phux_config::JoinedAccess)>>,
    ) -> Self {
        Self {
            id: id.into(),
            scopes,
            joined,
        }
    }

    pub(super) fn admit(principal: &Principal, grants: &[Effective], view: &ShareView) -> Self {
        let scopes = grants.iter().filter_map(grant_scope).collect();
        match principal {
            Principal::Share { id } => Self {
                id: id.clone(),
                scopes,
                joined: None,
            },
            Principal::Full { id, .. } => Self {
                id: id.clone(),
                scopes,
                joined: Some(
                    view.folders
                        .iter()
                        .map(|folder| (folder.name.clone(), folder.joined))
                        .collect(),
                ),
            },
        }
    }
}

/// Change-feed rows a full join may see.
///
/// `enabled = false` admits nothing. Otherwise the rows are the implicit
/// grant: `joined` and `exclude` come from the folder list, not a rewritten
/// read-write copy of it.
#[cfg(test)]
pub(super) fn rows_for_full_join(
    view: &ShareView,
    machine: &str,
    rows: Vec<ChangeRow>,
) -> Vec<ChangeRow> {
    if !view.enabled {
        return Vec::new();
    }
    let Some(full) = &view.full else {
        return Vec::new();
    };
    if !full.contains(machine) {
        return Vec::new();
    }
    let grants = super::access::implicit_grants(machine, &view.folders);
    let scopes = grants.iter().filter_map(grant_scope).collect();
    let joined = view
        .folders
        .iter()
        .map(|folder| (folder.name.clone(), folder.joined))
        .collect();
    filter_changes(
        &ChangePrincipal::admitted(machine, scopes, Some(joined)),
        rows,
    )
}

/// Rows from #3146's `collect`, after scope and redaction.
///
/// TODO(#3146): call this on `journal::collect`'s rows before they are
/// serialized. The list is empty until that journal exists.
pub(super) fn filter_changes(principal: &ChangePrincipal, rows: Vec<ChangeRow>) -> Vec<ChangeRow> {
    rows.into_iter()
        .filter_map(|row| visible_change(principal, row))
        .collect()
}

pub(super) fn changes(
    registry: &crate::workload::ReloadingWorkloadRegistry,
    principal: &Principal,
    door: &super::ShareDoor,
    response: Response,
) -> Response {
    if response.error != Some("not_yet_available") {
        return response;
    }
    let id = match principal {
        Principal::Share { id } | Principal::Full { id, .. } => id.as_str(),
    };
    if !door.acquire_feed(id) {
        return Response::bad("busy");
    }
    let view = door.view();
    let still = super::share_is_active(registry, principal, &view);
    if still {
        let grants = super::authority(registry, principal, &view);
        let kept = filter_changes(
            &ChangePrincipal::admit(principal, &grants, &view),
            Vec::new(),
        );
        debug_assert!(kept.is_empty());
    }
    door.release_feed(id);
    gate_feed(response, still)
}

/// A feed answer that was authorized when it started. If the credential
/// is gone now, the row is not returned.
pub(super) fn gate_feed(response: Response, still_active: bool) -> Response {
    if response.error == Some("not_yet_available") && !still_active {
        return Response::bad("unauthorized");
    }
    response
}

/// One principal may hold this many feed waits. Eight connections cannot
/// fill the whole table.
pub(super) const PER_PRINCIPAL_FEED_WAITERS: usize = 4;
pub(super) const FEED_SLOTS: usize = 32;

#[derive(Debug, Default)]
pub(super) struct FeedWaiters {
    total: usize,
    by_principal: std::collections::BTreeMap<String, usize>,
}

impl FeedWaiters {
    pub(super) fn try_acquire(&mut self, id: &str) -> bool {
        let held = self.by_principal.get(id).copied().unwrap_or(0);
        if held >= PER_PRINCIPAL_FEED_WAITERS || self.total >= FEED_SLOTS {
            return false;
        }
        self.by_principal.insert(id.to_owned(), held + 1);
        self.total += 1;
        true
    }

    pub(super) fn release(&mut self, id: &str) {
        let Some(held) = self.by_principal.get_mut(id) else {
            return;
        };
        *held = held.saturating_sub(1);
        if *held == 0 {
            self.by_principal.remove(id);
        }
        self.total = self.total.saturating_sub(1);
    }
}

/// `Some` when `principal` may see `row`. Another caller's credential id is cleared.
pub(crate) fn visible_change(principal: &ChangePrincipal, mut row: ChangeRow) -> Option<ChangeRow> {
    if full_join_hides(principal, &row.share) {
        return None;
    }
    let path = SharePath::parse(&row.path).ok()?;
    let covered = principal
        .scopes
        .iter()
        .any(|scope| scope.share.as_str() == row.share && scope.covers(&path));
    if !covered {
        return None;
    }
    if row.actor_credential != principal.id {
        row.actor_credential.clear();
    }
    Some(row)
}

/// `joined = none`, or a folder the full join was not given, hides every path.
/// A share credential is not governed by `joined`.
fn full_join_hides(principal: &ChangePrincipal, share: &str) -> bool {
    let Some(joined) = &principal.joined else {
        return false;
    };
    !matches!(
        joined
            .iter()
            .find(|(name, _)| name == share)
            .map(|(_, access)| *access),
        Some(JoinedAccess::Rw | JoinedAccess::Ro)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(share: &str, path: &str, actor: &str) -> ChangeRow {
        ChangeRow {
            share: share.to_owned(),
            path: path.to_owned(),
            actor_credential: actor.to_owned(),
        }
    }

    fn share_key(id: &str, grants: &[&str]) -> ChangePrincipal {
        ChangePrincipal {
            id: id.to_owned(),
            scopes: grants
                .iter()
                .map(|grant| ShareScope::parse(grant).expect("grant"))
                .collect(),
            joined: None,
        }
    }

    fn full_join(id: &str, grant: &str, share: &str, joined: JoinedAccess) -> ChangePrincipal {
        ChangePrincipal {
            id: id.to_owned(),
            scopes: vec![ShareScope::parse(grant).expect("grant")],
            joined: Some(vec![(share.to_owned(), joined)]),
        }
    }

    #[test]
    fn a_path_outside_the_grant_is_dropped() {
        let principal = share_key("me", &["rw@share:notes/docs"]);
        assert!(visible_change(&principal, row("notes", "other/a", "me")).is_none());
        assert!(visible_change(&principal, row("album", "docs/a", "me")).is_none());
        let kept = visible_change(&principal, row("notes", "docs/a", "me")).expect("inside");
        assert_eq!(kept.path, "docs/a");
        assert_eq!(kept.actor_credential, "me");
    }

    #[test]
    fn read_only_keeps_the_row_and_none_hides_the_folder() {
        let ro = full_join("me", "read@share:notes", "notes", JoinedAccess::Ro);
        let kept = visible_change(&ro, row("notes", "a", "me")).expect("ro still reads");
        assert_eq!(kept.actor_credential, "me");

        let hidden = full_join("me", "rw@share:notes", "notes", JoinedAccess::None);
        assert!(
            visible_change(&hidden, row("notes", "a", "me")).is_none(),
            "joined none hides every path in the folder"
        );
        assert!(visible_change(&hidden, row("notes", "", "me")).is_none());

        // An explicit share credential is not governed by `joined`.
        let key = share_key("me", &["rw@share:notes"]);
        assert!(visible_change(&key, row("notes", "a", "me")).is_some());
    }

    #[test]
    fn another_callers_credential_is_cleared() {
        let principal = share_key("me", &["rw@share:notes"]);
        let other = visible_change(&principal, row("notes", "a", "sha256:other")).expect("row");
        assert!(other.actor_credential.is_empty());
        let own = visible_change(&principal, row("notes", "a", "me")).expect("row");
        assert_eq!(own.actor_credential, "me");
        let scanner = visible_change(&principal, row("notes", "a", "")).expect("row");
        assert!(scanner.actor_credential.is_empty());
    }
}

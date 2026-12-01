//! Prefix authority for one share request.

use std::collections::BTreeSet;

use phux_config::{JoinedAccess, ShareEntry};
use phux_protocol::share::{ShareAccess, ShareScope};

use super::{Effective, ShareView};
use crate::workload::ReloadingWorkloadRegistry;

pub(super) fn share_grants(
    registry: &ReloadingWorkloadRegistry,
    id: &str,
    view: &ShareView,
) -> Vec<Effective> {
    let snapshot = registry.current();
    let Some(credential) = snapshot.lookup_share(id) else {
        return Vec::new();
    };
    let now = jiff::Timestamp::now().as_second();
    credential
        .share_scopes()
        .iter()
        .filter(|scope| scope.is_current_at(now) && folder_configured(view, scope.share.as_str()))
        .map(|scope| Effective {
            share: scope.share.as_str().to_owned(),
            prefix: scope.prefix.as_str().to_owned(),
            write: scope.access == ShareAccess::ReadWrite,
        })
        .collect()
}

/// Implicit access for one full-joined machine. Not owner-equivalent: the
/// folder list is the whole authority, `joined` narrows it, and `exclude`
/// drops a named machine. The first entry for a name wins.
pub(super) fn implicit_grants(name: &str, folders: &[ShareEntry]) -> Vec<Effective> {
    let mut seen = BTreeSet::new();
    let mut grants = Vec::new();
    for folder in folders {
        if !seen.insert(folder.name.clone()) || !valid_share_name(&folder.name) {
            continue;
        }
        if folder
            .exclude
            .iter()
            .any(|excluded| excluded.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let Some(write) = (match folder.joined {
            JoinedAccess::Rw => Some(true),
            JoinedAccess::Ro => Some(false),
            JoinedAccess::None => None,
        }) else {
            continue;
        };
        grants.push(Effective {
            share: folder.name.clone(),
            prefix: String::new(),
            write,
        });
    }
    grants
}

pub(super) fn folder_configured(view: &ShareView, name: &str) -> bool {
    view.folders.iter().any(|folder| folder.name == name)
}

pub(super) fn valid_share_name(name: &str) -> bool {
    phux_protocol::share::ShareName::parse(name).is_ok()
}

pub(super) fn allows(grants: &[Effective], share: &str, path: &str, write: bool) -> bool {
    let Ok(probe) = probe_scope(share, path) else {
        return false;
    };
    grants.iter().any(|grant| {
        (!write || grant.write)
            && grant.share == share
            && grant_scope(grant).is_some_and(|scope| scope.covers(&probe.prefix))
    })
}

pub(super) fn probe_scope(share: &str, path: &str) -> Result<ShareScope, ()> {
    let target = if path.is_empty() {
        share.to_owned()
    } else {
        format!("{share}/{path}")
    };
    ShareScope::from_target(ShareAccess::Read, &target).map_err(|_| ())
}

pub(super) fn grant_scope(grant: &Effective) -> Option<ShareScope> {
    let target = if grant.prefix.is_empty() {
        grant.share.clone()
    } else {
        format!("{}/{}", grant.share, grant.prefix)
    };
    let access = if grant.write {
        ShareAccess::ReadWrite
    } else {
        ShareAccess::Read
    };
    ShareScope::from_target(access, &target).ok()
}

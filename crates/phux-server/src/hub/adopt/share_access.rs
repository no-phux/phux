//! Prefix authority for one share request.

use std::collections::BTreeSet;

use phux_config::{JoinedAccess, ShareEntry};
use phux_protocol::share::{ShareAccess, ShareScope};

use super::{Effective, Principal, ShareView};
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

/// Unmarked satellites shipped before `link` existed. Patrick has not
/// decided whether an upgrade grants them share access. Until then, no.
pub(super) const fn legacy_unmarked_satellite_gets_share() -> bool {
    false
}

pub(super) const fn satellite_has_full_join(link: Option<phux_config::UplinkLink>) -> bool {
    match link {
        Some(phux_config::UplinkLink::Full) => true,
        None => legacy_unmarked_satellite_gets_share(),
        Some(_) => false,
    }
}

/// What the certificate is, before the config view is read.
pub(super) enum LeafClass {
    Share { id: String },
    Satellite { id: String, name: String },
    Reject,
}

pub(super) fn class_of_leaf(leaf: &[u8], registry: &ReloadingWorkloadRegistry) -> LeafClass {
    if let Some((id, _)) = registry.lookup_share_certificate(leaf) {
        return LeafClass::Share {
            id: id.as_str().to_owned(),
        };
    }
    if let Some((id, name)) = registry.lookup_satellite_certificate(leaf) {
        return LeafClass::Satellite { id, name };
    }
    LeafClass::Reject
}

/// A rejected certificate never reads the view. Both recognized kinds must
/// pass the enabled switch; a satellite also needs a positive full-join marker.
pub(super) fn view_after_class(
    class: LeafClass,
    view: impl FnOnce() -> ShareView,
) -> Result<Principal, &'static str> {
    const NOT_ADMITTED: &str = "not a share credential or a full join";
    if matches!(class, LeafClass::Reject) {
        return Err(NOT_ADMITTED);
    }
    let view = view();
    if !view.enabled {
        return Err("share is disabled");
    }
    match class {
        LeafClass::Share { id } => Ok(Principal::Share { id }),
        LeafClass::Satellite { id, name }
            if view
                .full
                .as_ref()
                .is_some_and(|names| names.contains(&name)) =>
        {
            Ok(Principal::Full { id, name })
        }
        _ => Err(NOT_ADMITTED),
    }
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

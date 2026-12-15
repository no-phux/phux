//! What the installed unit already says: its pinned socket, its TLS pair,
//! and whether it starts a hub.

use std::path::{Path, PathBuf};

use super::{
    HubEnsure, Manager, ServicePlan, ensure_hub_in_unit, ensure_hub_in_wrapper, live_unit,
    profile_suffix, unit_supervises,
};

/// The `PHUX_SOCKET` a unit pins, if any. Read from the unit because the
/// question is whether the server *this unit* supervises is alive.
pub(super) fn unit_socket_override(manager: Manager, body: &str) -> Option<PathBuf> {
    live_unit::unit_env(manager, body, "PHUX_SOCKET").map(PathBuf::from)
}

/// A reinstall from a shell that does not export `PHUX_WS_TLS_*` keeps the
/// pair the installed unit already carries, instead of silently dropping it.
pub(super) fn keep_installed_tls(plan: ServicePlan) -> ServicePlan {
    let Some(manager) = Manager::host() else {
        return plan;
    };
    let body = manager
        .unit_path(profile_suffix().as_deref())
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok());
    match body {
        Some(body) => inherit_unit_tls(plan, manager, &body),
        None => plan,
    }
}

/// [`keep_installed_tls`] against a unit body: only a whole pair is taken,
/// and only when the caller's environment supplied neither half.
pub(super) fn inherit_unit_tls(mut plan: ServicePlan, manager: Manager, body: &str) -> ServicePlan {
    if plan.cert.is_some() || plan.key.is_some() {
        return plan;
    }
    let env = |key| live_unit::unit_env(manager, body, key).map(PathBuf::from);
    if let (Some(cert), Some(key)) = (env("PHUX_WS_TLS_CERT"), env("PHUX_WS_TLS_KEY")) {
        plan.cert = Some(cert);
        plan.key = Some(key);
    }
    plan
}

/// Whether the installed unit supervising `socket_path` starts its server
/// with `--hub`; `None` when there is no such unit or it cannot be read.
pub(crate) fn unit_starts_hub(socket_path: &Path) -> Option<bool> {
    let manager = Manager::host()?;
    let unit_path = manager.unit_path(profile_suffix().as_deref()).ok()?;
    let body = std::fs::read_to_string(unit_path).ok()?;
    if !unit_supervises(manager, &body, socket_path) {
        return None;
    }
    let ensured = match ensure_hub_in_unit(manager, &body) {
        HubEnsure::Wrapper(path) => ensure_hub_in_wrapper(&std::fs::read_to_string(path).ok()?),
        ensured => ensured,
    };
    match ensured {
        HubEnsure::Current => Some(true),
        HubEnsure::Patched(_) => Some(false),
        HubEnsure::Wrapper(_) | HubEnsure::Unrecognized(_) => None,
    }
}

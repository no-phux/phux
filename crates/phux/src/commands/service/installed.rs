//! What the installed unit already says: its pinned socket, its TLS pair,
//! and whether it starts a hub.

use std::path::PathBuf;

use super::{Manager, ServicePlan, live_unit, profile_suffix};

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

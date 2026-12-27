//! Resolve and install the authority posture before binding remote entry points.

use crate::runtime::listeners::{AutoOverlayPorts, auto_overlay_gate_open};
use crate::runtime::workload_auth;
use crate::runtime::{ServerEnv, ServerError};
use phux_protocol::wire::{ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport};
use std::net::SocketAddr;
use tracing::{error, info};

/// Resolve the startup posture from `[policy] mode` and the entry points,
/// refuse contradictions (`docs/remote.md#who-can-connect`), and build its
/// engine. A `resuming` image never exits on a refusal (the old process is
/// gone): it takes [`crate::policy::PolicyPosture::resume_fallback`].
pub(in crate::runtime) fn startup_policy(
    env: &ServerEnv,
    policy: &phux_config::PolicyCfg,
    remote_listener: bool,
    resuming: bool,
) -> Result<
    (
        crate::policy::PolicyPosture,
        std::sync::Arc<dyn crate::policy::PolicyEngine>,
        Option<crate::policy::ResumeFallback>,
    ),
    ServerError,
> {
    let inputs = crate::policy::PostureInputs {
        mode: policy.mode,
        retired_workload_mtls_env: env.retired_workload_mtls,
        remote_listener,
        workload_authority_configured: env.workload_authority_configured(),
    };
    let (posture, fallback) = match crate::policy::PolicyPosture::resolve(inputs) {
        Ok(posture) => (posture, None),
        Err(refusal) if resuming => {
            let fallback = crate::policy::PolicyPosture::resume_fallback(inputs, refusal);
            error!(
                %refusal,
                posture = ?fallback.posture,
                remote_unbound = fallback.remote_dropped,
                "resumed across an upgrade with a configuration a cold start refuses; \
                 kept every pane and left the remote entry points unbound; fix the \
                 configuration, then `phux upgrade` again to bind them"
            );
            (fallback.posture, Some(fallback))
        }
        Err(refusal) => return Err(refusal.into()),
    };
    let engine = posture_policy_engine(env, policy, posture)?;
    Ok((posture, engine, fallback))
}

/// The listener on `addr`, which the policy mode has no place for.
pub(in crate::runtime) fn refused_listener(
    transport: RemoteListenerTransport,
    addr: SocketAddr,
) -> RemoteListenerSlot {
    RemoteListenerSlot::disabled(
        transport,
        Some(addr.to_string()),
        ListenerDisabledReason::PolicyModeRefused,
    )
}

pub(in crate::runtime) const fn refused_iroh() -> RemoteListenerSlot {
    RemoteListenerSlot::disabled(
        RemoteListenerTransport::Iroh,
        None,
        ListenerDisabledReason::PolicyModeRefused,
    )
}

/// The engine the posture calls for.
///
/// `paired` loads the workload authority here, before anything binds, so
/// missing, malformed, or unsafe material refuses to start
/// (`docs/remote.md#who-can-connect`).
pub(in crate::runtime) fn posture_policy_engine(
    env: &ServerEnv,
    policy: &phux_config::PolicyCfg,
    posture: crate::policy::PolicyPosture,
) -> Result<std::sync::Arc<dyn crate::policy::PolicyEngine>, ServerError> {
    use crate::policy::{PolicyPosture, ScopedPolicy};

    let engine: std::sync::Arc<dyn crate::policy::PolicyEngine> = match posture {
        PolicyPosture::Local => std::sync::Arc::new(ScopedPolicy::local()),
        PolicyPosture::Paired => {
            let authority = workload_auth::WorkloadAuth::configured(env)
                .map_err(ServerError::PolicyMaterial)?;
            std::sync::Arc::new(
                ScopedPolicy::paired(authority.registry).with_tailnet_owner(policy.tailnet_owner),
            )
        }
    };
    Ok(engine)
}

/// Whether a remote entry point is configured: a WebSocket or QUIC
/// listener (flag or environment) or a relay connector. With no
/// mode, or `local`, the server refuses to start beside one
/// (`docs/remote.md#who-can-connect`).
pub(in crate::runtime) const fn remote_listener_configured(
    ws_addr: Option<SocketAddr>,
    quic_addr: Option<SocketAddr>,
    connectors: bool,
) -> bool {
    ws_addr.is_some() || quic_addr.is_some() || connectors
}

/// Whether the auto-bound overlay listener may run: some overlay port is
/// unclaimed, its gate is open, and the posture admits a remote door, which
/// `[policy] mode = "local"` never does (`docs/remote.md#who-can-connect`).
///
/// With no mode set (`mode_unset`) the server is `local` too; where the
/// overlay listener would otherwise have bound, that is said once at info,
/// since such a host served it with no configuration before ADR-0179.
pub(crate) fn auto_overlay_allowed(
    ports: AutoOverlayPorts,
    no_auto_listen: bool,
    posture: crate::policy::PolicyPosture,
    mode_unset: bool,
    default_profile: bool,
) -> bool {
    let gate_open = ports.any() && auto_overlay_gate_open(no_auto_listen, default_profile);
    let local_only = posture.is_local();
    if gate_open && local_only && mode_unset {
        info!(
            "overlay listener not bound: no [policy] mode is set, so the server admits its \
             owner socket only; set [policy] mode = \"paired\" in config.toml to serve \
             enrolled clients over an overlay network"
        );
    }
    gate_open && !local_only
}

//! The listeners and records of this server for a 2.0 one, without its state.

use std::sync::Arc;

use phux_config::PolicyCfg;

use super::remote::build_quic_listener_for;
use crate::policy::{PolicyEngine, PolicyPosture, ScopedPolicy};
use crate::runtime::posture::startup_policy;
use crate::runtime::{ServerConfig, ServerEnv, ServerError};
use crate::transport::quic::QuicListener;

/// Who is let in, and the listener for the address in `env`. A server that
/// can't have it runs without, and the log says why.
pub(crate) fn listeners_of(
    policy: PolicyCfg,
    env: ServerEnv,
    resuming: bool,
) -> Result<(Arc<dyn PolicyEngine>, Option<QuicListener>), ServerError> {
    let config = ServerConfig {
        env,
        policy_mode: policy.mode,
        tailnet_owner: policy.tailnet_owner,
        ..ServerConfig::with_default_socket()
    };
    let addr = config.env.quic_addr;
    let (posture, engine, fallback) = startup_policy(&config, addr.is_some(), resuming)?;
    let engine = engine.unwrap_or_else(|| Arc::new(ScopedPolicy::local()));
    let addr = addr.filter(|_| !fallback.is_some_and(|fallback| fallback.remote_dropped));
    let is_paired = matches!(posture, PolicyPosture::Paired);
    let quic = addr.and_then(|addr| build_quic_listener_for(addr, is_paired, &config.env).0);
    let quic = quic.map(|quic| quic.with_tailnet_owner(policy.tailnet_owner));
    Ok((engine, quic))
}

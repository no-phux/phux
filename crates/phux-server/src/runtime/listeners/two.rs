//! The listeners and records of this server for a 2.0 one, without its state.

use std::net::SocketAddr;
use std::sync::Arc;

use phux_config::PolicyCfg;
use phux_protocol::wire::RemoteListenerTransport::{Quic, Wss};

use super::{ConfiguredListeners, Home, drive_accept_loops, serve_auto_overlay_listeners};
use crate::policy::{PolicyEngine, PolicyPosture, ScopedPolicy};
use crate::runtime::posture::{auto_overlay_allowed, refused_listener, startup_policy};
use crate::runtime::{ServerConfig, ServerEnv, ServerError};

/// Where a server is to be reached from elsewhere.
#[derive(Debug, Clone)]
pub(crate) struct Listening {
    pub(crate) env: Arc<ServerEnv>,
    pub(crate) tailnet_owner: bool,
    /// The addresses are there, and nobody may be let in on them.
    is_refused: bool,
    posture: PolicyPosture,
    is_mode_unset: bool,
}

impl Listening {
    /// Who is let in, and where. The addresses are those in `env`.
    ///
    /// # Errors
    ///
    /// The config and the addresses contradict each other, or the records of
    /// who was paired can't be used.
    pub(crate) fn of(
        policy: PolicyCfg,
        env: ServerEnv,
        resuming: bool,
    ) -> Result<(Arc<dyn PolicyEngine>, Self), ServerError> {
        let config = ServerConfig {
            env,
            policy_mode: policy.mode,
            tailnet_owner: policy.tailnet_owner,
            ..ServerConfig::with_default_socket()
        };
        let is_asked = config.env.ws_addr.is_some() || config.env.quic_addr.is_some();
        let (posture, engine, fallback) = startup_policy(&config, is_asked, resuming)?;
        let engine = engine.unwrap_or_else(|| Arc::new(ScopedPolicy::local()));
        let listening = Self {
            env: Arc::new(config.env),
            tailnet_owner: policy.tailnet_owner,
            is_refused: fallback.is_some_and(|fallback| fallback.remote_dropped),
            posture,
            is_mode_unset: policy.mode.is_none(),
        };
        Ok((engine, listening))
    }

    /// Whether only enrolled devices come in.
    pub(crate) const fn needs_record(&self) -> bool {
        matches!(self.posture, PolicyPosture::Paired)
    }

    /// Listen until the server stops: at the addresses that were asked for,
    /// and at this computer's own in its tailnet, as on 1.x.
    pub(crate) async fn serve(self, home: &impl Home) -> Result<(), ServerError> {
        let addr = |addr: Option<SocketAddr>| addr.filter(|_| !self.is_refused);
        let [ws, quic] = [self.env.ws_addr, self.env.quic_addr];
        if self.is_refused {
            for (transport, addr) in [(Wss, ws), (Quic, quic)] {
                if let Some(addr) = addr {
                    home.record(refused_listener(transport, addr));
                }
            }
        }
        let configured = ConfiguredListeners::bind(addr(ws), addr(quic), home).await;
        let ports = configured.unclaimed_overlay_ports();
        let gate = auto_overlay_allowed(
            ports,
            self.env.no_auto_listen,
            self.posture,
            self.is_mode_unset,
        );
        let mut accepts = configured.remote.accept_loops(home);
        let detect = phux_config::overlay::detect;
        accepts.push(Box::pin(serve_auto_overlay_listeners(
            gate, ports, detect, home,
        )));
        drive_accept_loops(accepts, home.stops()).await
    }
}

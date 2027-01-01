//! The listeners and records of this server for a 2.0 one, without its state.

use std::net::SocketAddr;
use std::sync::Arc;

use phux_config::instance::is_default_profile;
use phux_config::{ConnectorConfigEntry, PolicyCfg};
use phux_protocol::wire::RemoteListenerTransport::{Quic, Wss};

use super::retry::{First, until_alone};
use super::{ConfiguredListeners, Home, drive_accept_loops, serve_auto_overlay_listeners};
use crate::auth::ReloadingTokenStore;
use crate::connector::{ConnectorSpec, plan_connectors};
use crate::policy::{PolicyEngine, PolicyPosture};
use crate::runtime::posture::{
    auto_overlay_allowed, refused_iroh, refused_listener, remote_listener_configured,
    startup_policy,
};
use crate::runtime::services::{spawn_connector_supervisors, spawn_iroh_listener};
use crate::runtime::startup::{iroh_consumer_tokens, load_connector_consumer_tokens};
use crate::runtime::{ServerEnv, ServerError};
use crate::transport::iroh::IrohListen;

/// Where a server is reached beside its socket. Nowhere by default.
#[derive(Debug, Clone, Default)]
pub struct Listen {
    /// What the person's config says about others.
    pub policy: PolicyCfg,
    /// The addresses, and where the certificates, tokens and records are.
    pub env: ServerEnv,
    /// The relays that it is reached through.
    pub connectors: Vec<ConnectorConfigEntry>,
    /// The iroh endpoint, if it has one.
    pub iroh: Option<IrohListen>,
}

/// Where a server is to be reached from elsewhere.
#[derive(Debug, Clone)]
pub struct Listening {
    /// The addresses, and where the certificates, tokens and records are.
    pub env: Arc<ServerEnv>,
    /// Whether the owner's own devices come in by who they are on the tailnet.
    pub tailnet_owner: bool,
    /// The addresses are there, and nobody may be let in on them.
    is_refused: bool,
    posture: PolicyPosture,
    is_mode_unset: bool,
    connectors: Vec<ConnectorSpec>,
    iroh: Option<IrohListen>,
    /// What relayed and iroh devices are let in with.
    tokens: Option<Arc<ReloadingTokenStore>>,
}

impl Listening {
    /// Who is let in, and where. The addresses are those in `env`.
    ///
    /// # Errors
    ///
    /// The config and the addresses contradict each other, or the records of
    /// who was paired can't be used.
    pub fn of(
        listen: Listen,
        resuming: bool,
    ) -> Result<(Arc<dyn PolicyEngine>, Self), ServerError> {
        let Listen {
            policy,
            env,
            connectors,
            iroh,
        } = listen;
        let mut connectors = plan_connectors(&connectors)?;
        let is_asked = remote_listener_configured(
            env.ws_addr,
            env.quic_addr,
            !connectors.is_empty() || iroh.is_some(),
        );
        let (posture, engine, fallback) = startup_policy(&env, policy, is_asked, resuming)?;
        let is_refused = fallback.is_some_and(|fallback| fallback.remote_dropped);
        if is_refused {
            connectors.clear();
        }
        let relayed = load_connector_consumer_tokens(!connectors.is_empty(), &env)?;
        let has_iroh = iroh.is_some() && !is_refused;
        let tokens = iroh_consumer_tokens(has_iroh, relayed.as_ref(), &env);
        let listening = Self {
            env: Arc::new(env),
            tailnet_owner: policy.tailnet_owner,
            is_refused,
            posture,
            is_mode_unset: policy.mode.is_none(),
            connectors,
            iroh,
            tokens,
        };
        Ok((engine, listening))
    }

    /// Whether only enrolled devices come in.
    #[must_use]
    pub const fn needs_record(&self) -> bool {
        matches!(self.posture, PolicyPosture::Paired)
    }

    /// Whether nobody else is let in, whoever they are.
    #[must_use]
    pub const fn is_local(&self) -> bool {
        self.posture.is_local()
    }

    /// Listen until the server stops: at the addresses that were asked for,
    /// and at this computer's own in its tailnet, as on 1.x.
    pub async fn serve(mut self, home: &(impl Home + 'static)) -> Result<(), ServerError> {
        let addr = |addr: Option<SocketAddr>| addr.filter(|_| !self.is_refused);
        let [ws, quic] = [self.env.ws_addr, self.env.quic_addr];
        if self.is_refused {
            for (transport, addr) in [(Wss, ws), (Quic, quic)] {
                if let Some(addr) = addr {
                    home.record(refused_listener(transport, addr));
                }
            }
            if self.iroh.take().is_some() {
                home.record(refused_iroh());
            }
        }
        let ways = Ways {
            connectors: self.connectors,
            iroh: self.iroh,
            tokens: self.tokens,
        };
        let ways = tokio::task::spawn_local(ways.serve(home.clone()));
        let configured = ConfiguredListeners::bind(addr(ws), addr(quic), home).await;
        let ports = configured.unclaimed_overlay_ports();
        let gate = auto_overlay_allowed(
            ports,
            self.env.no_auto_listen,
            self.posture,
            self.is_mode_unset,
            is_default_profile(),
        );
        let mut accepts = configured.remote.accept_loops(home);
        let detect = phux_config::overlay::detect;
        accepts.push(Box::pin(serve_auto_overlay_listeners(
            gate, ports, detect, home,
        )));
        let ended = drive_accept_loops(accepts, home.stops()).await;
        // Devices would wait for one that went without a word.
        drop(ways.await);
        ended
    }
}

/// The ways to this computer that are no port here.
struct Ways {
    connectors: Vec<ConnectorSpec>,
    iroh: Option<IrohListen>,
    tokens: Option<Arc<ReloadingTokenStore>>,
}

impl Ways {
    /// Open them when no 1.x server has them, until this one stops.
    async fn serve(self, home: impl Home + 'static) {
        if self.connectors.is_empty() && self.iroh.is_none() {
            return;
        }
        if home.comes_first()() == First::Runs {
            tracing::info!("phux 1.x has the relays and iroh; waiting until it is gone");
        }
        if !until_alone(|| home.comes_first(), home.stops()).await {
            return;
        }
        spawn_connector_supervisors(self.connectors, self.tokens.as_ref(), &home);
        if let Some(iroh) = spawn_iroh_listener(self.iroh, self.tokens.as_ref(), &home).await {
            drop(iroh.await);
        }
    }
}

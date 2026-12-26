//! The listeners of a 1.x server.

use std::sync::Arc;

use phux_protocol::wire::RemoteListenerSlot;
use tokio_util::sync::CancellationToken;

use super::{Home, Waits};
use crate::runtime::ServerEnv;
use crate::runtime::apps::InputLane;
use crate::runtime::config::ServerError;
use crate::runtime::connections::accept_loop;
use crate::state::SharedState;
use crate::transport::Incoming;
use crate::transport::quic::QuicListener;

/// The server whose state this is.
#[derive(Clone)]
pub(in crate::runtime) struct One {
    pub(in crate::runtime) state: SharedState,
    pub(in crate::runtime) root_token: CancellationToken,
    pub(in crate::runtime) input_lane: Option<InputLane>,
}

impl Home for One {
    fn env(&self) -> Arc<ServerEnv> {
        self.state.with(|s| s.config().server_env.clone())
    }

    fn workload_mtls_required(&self) -> bool {
        self.state.with(|s| s.config().workload_mtls_required())
    }

    fn record(&self, slot: RemoteListenerSlot) {
        self.state.with_mut(|s| s.record_remote_listener(slot));
    }

    fn adopt(&self, listener: QuicListener) -> QuicListener {
        self.state
            .with_mut(|s| s.watch_quic_replies(listener.replies()));
        // The configured listener adopts satellites that dial in (ADR-0182); it
        // offers their ALPN only when it verifies workload certificates.
        listener
            .with_satellites(self.state.with(|s| s.federation().adopter()))
            .with_tailnet_owner(self.state.with(|s| s.config().tailnet_owner))
    }

    fn waits(&self) -> Waits {
        Waits::Briefly
    }

    fn stops(&self) -> &CancellationToken {
        &self.root_token
    }

    async fn accept<L: Incoming>(&self, listener: &L) -> Result<(), ServerError> {
        accept_loop(
            listener,
            self.state.clone(),
            self.root_token.clone(),
            self.input_lane.clone(),
        )
        .await
    }
}

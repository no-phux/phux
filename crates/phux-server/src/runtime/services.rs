//! Start server-owned background work and fold it into graceful shutdown.

use crate::runtime::listeners::Home;
use crate::runtime::listeners::remote::connector_inner_tls;
use tracing::{error, info, warn};

/// Supervise the planned outbound connectors. Nothing to supervise without a
/// consumer-token store, which only exists when connectors were configured.
pub(in crate::runtime) fn spawn_connector_supervisors(
    specs: Vec<crate::connector::ConnectorSpec>,
    consumer_tokens: Option<&std::sync::Arc<crate::auth::ReloadingTokenStore>>,
    home: &(impl Home + 'static),
) {
    let Some(tokens) = consumer_tokens else {
        return;
    };
    let Some(inner) = connector_inner_tls(home.workload_mtls_required(), &home.env()) else {
        // Fail closed in every posture: a bridged consumer is admitted only
        // inside its end-to-end session, so the relay never reads it
        // (ADR-0180).
        // Named per connector, beside the cause logged above, so an embedder
        // that used to ride the plain relayed stream sees exactly which
        // routes went dark and why (ADR-0180 Decision 6).
        for spec in &specs {
            error!(
                connector = %spec,
                "relay connector disabled: the end-to-end TLS session every relayed consumer \
                 now runs could not be built; fix the cause logged above (an embedder \
                 supplies the server certificate and key as ServerEnv tls_cert/tls_key)"
            );
        }
        return;
    };
    crate::connector::spawn_connectors(specs, tokens, &inner, home);
}

/// Bind the iroh endpoint when `[iroh] enabled`, record its row, and serve
/// it. Every stream is admitted like a relayed consumer, so it shares the
/// connectors' consumer-token store and their end-to-end session.
///
/// The returned task ends once the endpoint has closed after the server
/// stops; shutdown awaits it so the close reaches every device.
pub(in crate::runtime) async fn spawn_iroh_listener(
    listen: Option<crate::transport::iroh::IrohListen>,
    consumer_tokens: Option<&std::sync::Arc<crate::auth::ReloadingTokenStore>>,
    home: &(impl Home + 'static),
) -> Option<tokio::task::JoinHandle<()>> {
    use phux_protocol::wire::{
        ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport,
    };
    let listen = listen?;
    let record = |slot| home.record(slot);
    let disabled =
        |reason| RemoteListenerSlot::disabled(RemoteListenerTransport::Iroh, None, reason);
    let Some(tokens) = consumer_tokens else {
        record(disabled(ListenerDisabledReason::TokenStoreLoadFailed));
        return None;
    };
    let Some(inner) = connector_inner_tls(home.workload_mtls_required(), &home.env()) else {
        error!(
            "iroh endpoint disabled: the end-to-end TLS session every iroh consumer runs \
             could not be built; fix the cause logged above"
        );
        record(disabled(ListenerDisabledReason::TlsSetupFailed));
        return None;
    };
    let path = listen.secret.clone().unwrap_or_else(|| {
        crate::transport::iroh::secret_path(&phux_config::instance::state_dir())
    });
    let secret = match crate::transport::iroh::load_or_create_secret(&path) {
        Ok(secret) => secret,
        Err(err) => {
            error!(error = %err, "iroh endpoint disabled: its key is unusable");
            record(disabled(ListenerDisabledReason::CertProvisionFailed));
            return None;
        }
    };
    let incoming = match crate::transport::iroh::IrohIncoming::bind(
        secret,
        listen.discovery,
        &listen.relays,
        listen.bind,
        std::sync::Arc::clone(tokens),
        inner,
    )
    .await
    {
        Ok(incoming) => incoming,
        Err(err) => {
            warn!(error = %err, "failed to bind the iroh endpoint; it stays off");
            record(disabled(ListenerDisabledReason::BindFailed));
            return None;
        }
    };
    let address = phux_dial::iroh::address(&incoming.id());
    info!(endpoint = %address, "iroh listening");
    record(RemoteListenerSlot::bound(
        RemoteListenerTransport::Iroh,
        address,
    ));
    let home = home.clone();
    Some(tokio::task::spawn_local(async move {
        if let Err(error) = home.accept(&incoming).await {
            warn!(%error, "iroh endpoint stopped");
        }
        incoming.close().await;
    }))
}

#[cfg(test)]
mod tests {
    use super::drain_engines;
    use crate::runtime::apps::document::engine::{DocumentActor, TreeDocument};
    use crate::runtime::test_support::local;
    use crate::state::SharedState;
    use std::cell::Cell;
    use std::rc::Rc;
    use tokio_util::sync::CancellationToken;

    /// An engine spawned while the drain runs (a late accept on a delegated
    /// listener) is drained too, not left in a fresh set for the `LocalSet`
    /// drop to abort mid-teardown.
    #[tokio::test(flavor = "current_thread")]
    async fn an_engine_spawned_during_the_drain_is_drained() {
        let state = SharedState::new();
        let (parent, first, late) = state.with_mut(|s| {
            let (_, parent) = s.seed_session("work");
            let mut tree = || {
                s.create_document(
                    parent,
                    phux_core::LaunchSpec::Tree(phux_core::resource::TreeLaunch {
                        target: "test-app".into(),
                    }),
                    &phux_core::Actor::owner(),
                )
                .unwrap()
            };
            (parent, tree(), tree())
        });
        let torn_down = Rc::new(Cell::new(false));
        let first_token = CancellationToken::new();
        let first_bundle = DocumentActor::<TreeDocument>::build(parent, "a", first_token.clone());
        // The first engine spawns the late one once the drain cancels it.
        let spawner = {
            let (state, torn_down, token) = (state.clone(), torn_down.clone(), first_token.clone());
            async move {
                token.cancelled().await;
                let late_token = CancellationToken::new();
                let bundle = DocumentActor::<TreeDocument>::build(parent, "b", late_token.clone());
                let teardown = {
                    let token = late_token.clone();
                    async move {
                        token.cancelled().await;
                        tokio::task::yield_now().await;
                        torn_down.set(true);
                    }
                };
                state.with_mut(|s| {
                    s.spawn_resource_actor(late, bundle.handle, late_token, teardown)
                        .unwrap();
                });
            }
        };
        local(async {
            state.with_mut(|s| {
                s.spawn_resource_actor(first, first_bundle.handle, first_token, spawner)
                    .unwrap();
            });
            drain_engines(&state).await;
        })
        .await;
        assert!(torn_down.get(), "the late engine was not drained");
    }
}

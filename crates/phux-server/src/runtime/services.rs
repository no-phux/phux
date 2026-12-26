//! Start server-owned background work and fold it into graceful shutdown.

use crate::runtime::apps::InputLane;

use crate::runtime::listeners::remote::connector_inner_tls;
use crate::state::SharedState;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

/// Floor on the idle watchdog's re-check interval, so an already-expired
/// budget never spins the runtime with zero-length sleeps.
const IDLE_WATCH_MIN_INTERVAL: Duration = Duration::from_millis(50);

/// Cancel the root token once no client connection has been open for
/// `idle_limit` (ADR-0063). "Unattended" means zero open connections, not
/// zero attached clients, so a harness driving only one-shot verbs is not
/// reaped mid-script. Cancelling the root token takes the same graceful
/// teardown path as Ctrl-C.
pub(in crate::runtime) fn spawn_idle_exit_watchdog(
    state: SharedState,
    idle_limit: Duration,
    root_token: CancellationToken,
) {
    tokio::task::spawn_local(async move {
        loop {
            // While a client is connected `idle_since` is `None`; re-check
            // after a full interval.
            let remaining = state.with(|s| {
                s.lifecycle().idle_since().map_or(idle_limit, |since| {
                    idle_limit.saturating_sub(since.elapsed())
                })
            });
            let nap = remaining.max(IDLE_WATCH_MIN_INTERVAL);
            tokio::select! {
                () = root_token.cancelled() => return,
                () = tokio::time::sleep(nap) => {}
            }
            // Re-read: a client may have come and gone while we slept.
            let expired = state.with(|s| {
                s.lifecycle()
                    .idle_since()
                    .is_some_and(|since| since.elapsed() >= idle_limit)
            });
            if expired {
                if !root_token.is_cancelled() {
                    info!(
                        idle_limit_secs = idle_limit.as_secs_f64(),
                        "unattended for the configured idle limit; server exiting"
                    );
                    state.with_mut(crate::state::ServerState::flush_reports_before_shutdown);
                    root_token.cancel();
                }
                return;
            }
        }
    });
}

/// Bound on engine teardown at shutdown: a PTY pane's hangup grace, its
/// reap, and its two bridge-thread joins (500 ms each in phux-terminal),
/// with slack. Engines tear down concurrently, so this is not per pane.
const ENGINE_DRAIN_TIMEOUT: Duration = Duration::from_secs(3);

/// Cancel every engine and wait, bounded, for each to finish its teardown.
/// Dropping the `LocalSet` instead aborts a pane inside its hangup grace,
/// before the `SIGKILL` backstop, so a child that ignores `SIGHUP` outlives
/// the server holding its PTY. That includes a pane already killed, whose
/// reply precedes the grace. An engine spawned during the drain (a late
/// accept on a delegated or ephemeral listener) lands in the table again;
/// the next pass retires it too.
pub(in crate::runtime) async fn drain_engines(state: &SharedState) {
    let mut engines = tokio::task::JoinSet::new();
    let drained = tokio::time::timeout(ENGINE_DRAIN_TIMEOUT, async {
        loop {
            engines = state.with_mut(|s| s.resources_mut().retire_engines());
            if engines.is_empty() {
                return;
            }
            while engines.join_next().await.is_some() {}
        }
    })
    .await;
    if drained.is_err() {
        warn!(
            remaining = engines.len(),
            "engines missed the shutdown teardown budget; aborting them"
        );
    }
}

/// Fold the external shutdown future into the root token. `spawn_local` (not
/// `tokio::spawn`) because the runtime is current-thread with no worker pool.
pub(in crate::runtime) fn spawn_shutdown_folder<F>(
    shutdown: F,
    state: &SharedState,
    root_token: &CancellationToken,
) where
    F: Future<Output = ()> + 'static,
{
    let token = root_token.clone();
    let state = state.clone();
    tokio::task::spawn_local(async move {
        shutdown.await;
        debug!("shutdown future resolved; cancelling root token");
        // Records of what the teardown ends stay for the next start to
        // reconcile, as after a crash.
        state.with_mut(crate::state::ServerState::flush_reports_before_shutdown);
        token.cancel();
    });
}

/// Everything the config-reload doorbell re-reads: `[[satellites]]`,
/// uplinks, plugins, what a new pane opens with, and standing
/// mirrors/producers. `Err` is why the
/// satellites or uplinks kept running as they were; plugins reconcile later
/// and report on their own.
pub(in crate::runtime) fn reload_config(state: &SharedState) -> Result<ReloadedConfig, String> {
    let reread = state.with_mut(|s| s.config_sections_mut().clone()).reread();
    let reread = reread.and_then(Result::ok);
    let satellites = crate::hub::reload_satellites(state);
    let uplinks = crate::uplink::reload_uplinks(state);
    state.reload_sidecars();
    let mut not_applied = state.reload_standing();
    satellites.and(uplinks)?;
    let changed = reread.map(|reread| {
        not_applied.extend_from_slice(&reread.waiting);
        let changed = reread.changed.clone();
        state.with_mut(|s| {
            s.config_mut().take_defaults(&reread.config.defaults);
            s.config_sections_mut().commit(reread);
        });
        crate::keep_awake::nudge();
        changed
    });
    Ok(ReloadedConfig {
        changed,
        not_applied,
    })
}

/// What an applied reload did.
pub(in crate::runtime) struct ReloadedConfig {
    /// The top-level sections that changed since the last applied config,
    /// `None` when the server cannot say.
    pub(in crate::runtime) changed: Option<Vec<String>>,
    /// Each standing mirror or producer that does not run as its entry says,
    /// and each changed setting that waits for the next start, with the reason.
    pub(in crate::runtime) not_applied: Vec<String>,
}

/// Treat SIGHUP as a config reload, never an exit: the default disposition
/// killed the server and every pane process with it. Installed synchronously
/// so the default is replaced before this returns.
pub(in crate::runtime) fn spawn_hangup_reload(state: &SharedState, root_token: &CancellationToken) {
    use tokio::signal::unix::{SignalKind, signal};
    let mut hangup = match signal(SignalKind::hangup()) {
        Ok(hangup) => hangup,
        Err(err) => {
            warn!(%err, "server: could not install a SIGHUP handler; a SIGHUP will stop this server");
            return;
        }
    };
    let state = state.clone();
    let token = root_token.clone();
    tokio::task::spawn_local(async move {
        loop {
            tokio::select! {
                () = token.cancelled() => return,
                received = hangup.recv() => {
                    if received.is_none() {
                        return;
                    }
                    info!("SIGHUP: reloading config (satellites, uplinks, plugins, mirrors)");
                    // Each refusal is already logged where it happened.
                    let _ = reload_config(&state);
                }
            }
        }
    });
}

/// Arm the idle-exit watchdog (ADR-0063) before the seed/resume paths, so a
/// server nobody ever dials still exits.
pub(in crate::runtime) fn arm_idle_exit(
    state: &SharedState,
    exit_after_idle: Option<Duration>,
    root_token: &CancellationToken,
) {
    let Some(idle_limit) = exit_after_idle else {
        return;
    };
    info!(
        idle_limit_secs = idle_limit.as_secs_f64(),
        "ephemeral server: will exit when unattended for the idle limit"
    );
    spawn_idle_exit_watchdog(state.clone(), idle_limit, root_token.clone());
}

/// Retry bounded lifecycle evidence independently of clients and live engines.
pub(in crate::runtime) fn spawn_activation_report_retry(
    state: &SharedState,
    root_token: &CancellationToken,
) {
    let state = state.clone();
    let token = root_token.clone();
    let wake = state.with(crate::state::ServerState::activation_report_wake);
    tokio::task::spawn_local(async move {
        let mut delay = Duration::from_millis(20);
        let cap = Duration::from_secs(2);
        loop {
            tokio::select! {
                () = token.cancelled() => return,
                () = wake.notified() => {}
            }
            loop {
                if token.is_cancelled() {
                    return;
                }
                let (pending, idle) = state.with_mut(|server| {
                    server.retry_activation_reports();
                    (
                        server.has_pending_activation_reports(),
                        server.self_exit_due(),
                    )
                });
                if !pending {
                    if idle {
                        info!(
                            "lifecycle persistence settled; nothing left running after serving clients"
                        );
                        token.cancel();
                        return;
                    }
                    delay = Duration::from_millis(20);
                    break;
                }
                tokio::select! {
                    () = token.cancelled() => return,
                    () = wake.notified() => {
                        delay = Duration::from_millis(20);
                    }
                    () = tokio::time::sleep(delay) => {
                        delay = (delay * 2).min(cap);
                    }
                }
            }
        }
    });
}

/// Spawn the hook dispatcher before the seed/resume paths, so a pre-seeded
/// pane fires `after-new-pane` too. Retain an empty owner for live reload.
pub(in crate::runtime) fn install_hook_dispatcher(
    state: &SharedState,
    catalog: crate::hooks::HookCatalog,
    socket_path: PathBuf,
    state_dir: &Path,
) {
    // Keep the existing owner even when initially empty, so reload can enable
    // the first event hook without restarting the server.
    let dispatcher = crate::hooks::spawn_hook_dispatcher(
        catalog,
        Some(socket_path),
        Some(state_dir.join(phux_plugin::run_log::RUN_LOG_FILE)),
    );
    state.with_mut(|s| s.set_hook_dispatcher(dispatcher));
}

/// Start supervising the `[[startup]]` sidecars. The caller awaits the task
/// before the `LocalSet` drops.
pub(in crate::runtime) fn install_sidecars(
    state: &SharedState,
    cfg: crate::plugin_startup::PluginStartupConfig,
    socket: PathBuf,
    root: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    let (incarnation, hooks) = state.with(|server| {
        let incarnation = server.lifecycle().server_incarnation();
        (
            incarnation.as_bytes().to_vec(),
            server.hook_dispatcher().cloned(),
        )
    });
    let (sidecars, task) = crate::plugin_startup::install(cfg, socket, incarnation, hooks, root);
    state.with_mut(|server| server.set_plugin_startup(sidecars));
    task
}

/// Spawn one link supervisor per validated satellite (ADR-0038) and mirror
/// the relay registry and supervisors into shared state, where a registry
/// reload finds them.
pub(in crate::runtime) fn spawn_hub_links(
    state: &SharedState,
    hub_table: Option<&crate::hub::HubTable>,
    source: Option<crate::hub::SatelliteSource>,
    root_token: &CancellationToken,
) {
    let Some(table) = hub_table else {
        return;
    };
    let relays = crate::hub::relay::HubRelays::default();
    let ssh_program = state.with(|s| s.config().server_env.clone().ssh_program());
    let adopter = state.with(|s| s.federation().adopter());
    let bootstrap = crate::runtime::apps::terminal::bootstrap_capabilities(state);
    let mut links = crate::hub::link::HubLinks::new(
        relays.clone(),
        root_token,
        ssh_program,
        adopter,
        bootstrap,
    );
    for (host, entry) in table.iter() {
        links.start(host, entry, state);
    }
    state.with_mut(|s| {
        s.federation_mut().set_relays(relays);
        s.federation_mut().set_links(links, source);
    });
}

/// Supervise the planned outbound connectors. Nothing to supervise without a
/// consumer-token store, which only exists when connectors were configured.
pub(in crate::runtime) fn spawn_connector_supervisors(
    specs: Vec<crate::connector::ConnectorSpec>,
    consumer_tokens: Option<&std::sync::Arc<crate::auth::ReloadingTokenStore>>,
    state: &SharedState,
    input_lane: Option<&InputLane>,
    root_token: &CancellationToken,
) {
    let Some(tokens) = consumer_tokens else {
        return;
    };
    let paired = state.with(|s| s.config().workload_mtls_required());
    let env = state.with(|s| s.config().server_env.clone());
    let Some(inner) = connector_inner_tls(paired, &env) else {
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
    crate::connector::spawn_connectors(specs, tokens, &inner, state, input_lane, root_token);
}

/// Bind the iroh endpoint when `[iroh] enabled`, record its row, and serve
/// it. Every stream is admitted like a relayed consumer, so it shares the
/// connectors' consumer-token store and their end-to-end session.
///
/// The returned task ends once the endpoint has closed after `root_token`
/// is cancelled; shutdown awaits it so the close reaches every device.
pub(in crate::runtime) async fn spawn_iroh_listener(
    listen: Option<crate::transport::iroh::IrohListen>,
    consumer_tokens: Option<&std::sync::Arc<crate::auth::ReloadingTokenStore>>,
    state: &SharedState,
    input_lane: Option<&InputLane>,
    root_token: &CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    use phux_protocol::wire::{
        ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport,
    };
    let listen = listen?;
    let record = |slot| state.with_mut(|s| s.record_remote_listener(slot));
    let disabled =
        |reason| RemoteListenerSlot::disabled(RemoteListenerTransport::Iroh, None, reason);
    let Some(tokens) = consumer_tokens else {
        record(disabled(ListenerDisabledReason::TokenStoreLoadFailed));
        return None;
    };
    let paired = state.with(|s| s.config().workload_mtls_required());
    let env = state.with(|s| s.config().server_env.clone());
    let Some(inner) = connector_inner_tls(paired, &env) else {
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
    let state = state.clone();
    let input_lane = input_lane.cloned();
    let cancel = root_token.child_token();
    Some(tokio::task::spawn_local(async move {
        if let Err(error) = crate::runtime::accept_loop(&incoming, state, cancel, input_lane).await
        {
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

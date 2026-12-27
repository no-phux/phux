//! Validate and install persistent server state before the accept loops run.

use crate::runtime::ServerEnv;
use crate::runtime::config::ServerError;

/// Load the consumer-token store relay connectors and the iroh endpoint
/// authenticate consumers with, when `needed`. Token contents stay on disk
/// and are re-read by each supervisor attempt; only the store's presence is
/// checked here.
pub(in crate::runtime) fn load_connector_consumer_tokens(
    needed: bool,
    env: &ServerEnv,
) -> Result<Option<std::sync::Arc<crate::auth::ReloadingTokenStore>>, ServerError> {
    if !needed {
        return Ok(None);
    }
    let path = env.tokens_path();
    if let Err(refusal) = phux_config::production::refuse_dev_on_production_state(&path) {
        return Err(ServerError::ConnectorTokenStore {
            path,
            source: crate::auth::AuthError::ProductionStore(refusal),
        });
    }
    let store = crate::auth::ReloadingTokenStore::load(path.clone()).map_err(|source| {
        ServerError::ConnectorTokenStore {
            path: path.clone(),
            source,
        }
    })?;
    Ok(Some(std::sync::Arc::new(store)))
}

/// The consumer-token store the iroh endpoint authenticates with: the
/// connectors' when they loaded one. Unlike theirs, a store the endpoint
/// cannot load disables only the endpoint (its listener row stays absent):
/// `phux pair --iroh` turns it on and restarts in place, and that must
/// never take the panes down.
pub(in crate::runtime) fn iroh_consumer_tokens(
    iroh: bool,
    connectors: Option<&std::sync::Arc<crate::auth::ReloadingTokenStore>>,
    env: &ServerEnv,
) -> Option<std::sync::Arc<crate::auth::ReloadingTokenStore>> {
    if let Some(tokens) = connectors {
        return Some(std::sync::Arc::clone(tokens));
    }
    if !iroh {
        return None;
    }
    load_connector_consumer_tokens(true, env)
        .inspect_err(|error| tracing::warn!(%error, "iroh endpoint not started"))
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// While another server holds the path's lock, a cold start refuses even
    /// when the socket looks dead (a busy server's full backlog refuses a
    /// connect too) and leaves the entry alone. Once the holder is gone, the
    /// same stale entry is reaped and bound.
    #[tokio::test]
    async fn a_held_socket_lock_refuses_instead_of_unlinking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("phux.sock");
        // Bound then dropped: the file stays, nothing accepts on it.
        drop(std::os::unix::net::UnixListener::bind(&socket).expect("bind"));
        let holder = SocketLock::acquire(&socket).expect("first lock");

        let refused = adopt_or_bind_listener(&socket, None).await;
        assert!(
            matches!(refused, Err(ServerError::SocketBusy(_))),
            "{:?}",
            refused.err()
        );
        assert!(socket.exists(), "the lock holder's socket entry survives");

        drop(holder);
        let (_listener, lock) = adopt_or_bind_listener(&socket, None)
            .await
            .expect("an unheld stale socket is reaped");
        assert!(lock.is_some());
    }

    /// A store another server holds (on another machine sharing this home,
    /// where the socket locks cannot see each other) refuses a cold start
    /// and is only warned about on a resume, which already owns its panes.
    #[test]
    fn a_held_store_refuses_a_cold_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("org").join("v1.sqlite3");
        let location = crate::OrgStoreLocation::Path(store.clone());
        let holder = lock_org_store(&location, false)
            .expect("first lock")
            .expect("a path store is locked");

        let refused = lock_org_store(&location, false);
        assert!(
            matches!(
                refused,
                Err(ServerError::OrgStore(crate::org_store::StoreError::InUse(ref path))) if *path == store
            ),
            "{:?}",
            refused.err()
        );
        assert!(matches!(lock_org_store(&location, true), Ok(None)));

        drop(holder);
        assert!(matches!(lock_org_store(&location, false), Ok(Some(_))));
        assert!(matches!(
            lock_org_store(&crate::OrgStoreLocation::Memory, false),
            Ok(None)
        ));
    }
}

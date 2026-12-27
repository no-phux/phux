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
}

//! The registry of per-satellite relay handles, and failing requests while a link is down.

use super::{Arc, BTreeMap, Mutex, RelayHandle, SatelliteHost};

/// Shared registry of per-satellite [`RelayHandle`]s; empty on a non-hub
/// server.
#[derive(Debug, Clone, Default)]
pub(crate) struct HubRelays {
    inner: Arc<Mutex<BTreeMap<SatelliteHost, RelayHandle>>>,
}

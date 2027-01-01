//! Public endpoint selection from the running server's actual listeners.

use std::net::SocketAddr;
use std::path::Path;

use super::PairHost;
use super::addresses::{resolve_quic_endpoint, resolve_server_url};
use super::live::query_live_listeners;
use super::paired_mode::bound_or_refusal;

/// The `HOST:PORT` another machine dials this server's live QUIC listener at,
/// resolved as a pairing link's `quic` is (overlay address, `MagicDNS`
/// name). While phux 1.x has the configured port, it is the one that stands in
/// for it: a machine that joins looks for no other. `Ok(None)` when no QUIC
/// listener is bound or it binds loopback.
pub(crate) fn advertised_quic_endpoint(socket: &Path) -> Result<Option<String>, String> {
    let live = bound_or_refusal(socket, query_live_listeners(socket))?;
    let overlay = phux_config::overlay::detect();
    let magic_dns = phux_config::overlay::detect_magic_dns();
    Ok(
        resolve_quic_endpoint(&overlay, magic_dns.as_ref(), live.quic_now_addr())
            .map(|endpoint| endpoint.trim_start_matches("quic://").to_owned()),
    )
}

/// Where a browser reaches this server.
pub(crate) struct Advertised {
    pub(crate) url: String,
    /// What the listener is bound to.
    pub(crate) bound: SocketAddr,
}

/// The `wss://` URL a browser dials the live WebSocket listener at, resolved
/// as a pairing link's `url` is; `host` wins. `Ok(None)` when no such
/// listener is bound, or only for this computer and no `host` is named.
pub(crate) fn advertised_wss_url(
    socket: &Path,
    host: Option<&PairHost>,
) -> Result<Option<Advertised>, String> {
    let live = bound_or_refusal(socket, query_live_listeners(socket))?;
    let Some(bound) = live.wss_addr() else {
        return Ok(None);
    };
    let overlay = phux_config::overlay::detect();
    let magic_dns = host
        .is_none()
        .then(phux_config::overlay::detect_magic_dns)
        .flatten();
    let magic_dns = magic_dns.as_ref();
    let url = resolve_server_url(host, &overlay, magic_dns, Some(bound));
    Ok(url.map(|url| Advertised { url, bound }))
}

//! Where a device reaches this server, and under which names.

use std::net::{IpAddr, SocketAddr};

use phux_config::overlay::MagicDns;

use super::{LiveListeners, PairHost};

/// Every address a single pairing run knows about.
pub(super) struct PairAddresses {
    /// Detected overlay addresses, printed as "dial one of these".
    pub(super) overlay: Vec<IpAddr>,
    /// What the running server has bound.
    pub(super) live: LiveListeners,
    /// The ws(s):// fallback URL the link embeds, when one can be resolved.
    pub(super) server_url: Option<String>,
    /// The preferred quic:// endpoint, only when the live bind is dialable.
    pub(super) quic_endpoint: Option<String>,
    /// The names a certificate minted for this run must claim.
    pub(super) advertised: Vec<String>,
    /// The `MagicDNS` name an endpoint was named by, when one was.
    pub(super) magic_dns_name: Option<String>,
}

impl PairAddresses {
    /// Phone QRs need an advertised route. Explicit machine-readable enrollment
    /// can use a bound loopback listener without advertising it to a phone.
    pub(super) const fn enrollment_endpoint_ready(&self, camera: bool) -> bool {
        if camera {
            self.quic_endpoint.is_some()
        } else {
            self.live.quic.is_some()
        }
    }

    /// The advertised names an existing certificate is warned about. The
    /// `MagicDNS` name is claimed by a certificate this run generates but is
    /// not warned about: it stands for an overlay address that is checked,
    /// the server's own listener provisions most certificates without it,
    /// and phux's pinning clients never check it.
    pub(super) fn checked_names(&self) -> Vec<String> {
        self.advertised
            .iter()
            .filter(|name| self.magic_dns_name.as_ref() != Some(*name))
            .cloned()
            .collect()
    }
}

/// Resolve every address this run advertises. Runs before the certificate
/// is provisioned, because SANs are chosen at generation time.
/// `--host` is the operator's own claim about how devices reach the server,
/// so it keeps the link on addresses rather than consulting `MagicDNS`.
pub(super) fn resolve_pair_addresses(
    host: Option<&PairHost>,
    live: LiveListeners,
) -> PairAddresses {
    let overlay = phux_config::overlay::detect();
    let magic_dns = host
        .is_none()
        .then(phux_config::overlay::detect_magic_dns)
        .flatten();
    let server_url = resolve_server_url(host, &overlay, magic_dns.as_ref(), live.wss_addr());
    let quic_endpoint = resolve_quic_endpoint(&overlay, magic_dns.as_ref(), live.quic_addr());
    let advertised = advertised_names(server_url.as_deref(), quic_endpoint.as_deref(), &overlay);
    let magic_dns_name = magic_dns.map(|magic_dns| magic_dns.name).filter(|name| {
        let named = |endpoint: &Option<String>| {
            endpoint
                .as_deref()
                .is_some_and(|endpoint| endpoint.contains(&format!("://{name}:")))
        };
        named(&server_url) || named(&quic_endpoint)
    });
    PairAddresses {
        overlay,
        live,
        server_url,
        quic_endpoint,
        advertised,
        magic_dns_name,
    }
}

/// Turn a live listener bind into a device-dialable endpoint. An unspecified
/// bind (`0.0.0.0`/`::`) uses the first overlay address; loopback is not
/// advertised to another device. An address the host's `MagicDNS` name stands
/// for is named by that name instead, so the link survives the
/// tailnet reassigning the address.
pub(super) fn resolve_bound_endpoint(
    scheme: &str,
    overlay: &[IpAddr],
    magic_dns: Option<&MagicDns>,
    bound: Option<SocketAddr>,
) -> Option<String> {
    let bound = bound?;
    let ip = if bound.ip().is_unspecified() {
        overlay
            .iter()
            .copied()
            .find(|candidate| candidate.is_ipv4() == bound.ip().is_ipv4())?
    } else if bound.ip().is_loopback() {
        return None;
    } else {
        bound.ip()
    };
    if let Some(magic_dns) = magic_dns.filter(|magic_dns| magic_dns.names(ip)) {
        return Some(format!("{scheme}://{}:{}", magic_dns.name, bound.port()));
    }
    Some(format!("{scheme}://{}", SocketAddr::new(ip, bound.port())))
}

/// An explicit `--host` wins over the live wss listener.
pub(super) fn resolve_server_url(
    host: Option<&PairHost>,
    overlay: &[IpAddr],
    magic_dns: Option<&MagicDns>,
    bound_wss: Option<SocketAddr>,
) -> Option<String> {
    if let Some(host) = host {
        return Some(host.0.clone());
    }
    resolve_bound_endpoint("wss", overlay, magic_dns, bound_wss)
}

/// Resolve the preferred raw-QUIC endpoint from the running listener only.
pub(super) fn resolve_quic_endpoint(
    overlay: &[IpAddr],
    magic_dns: Option<&MagicDns>,
    bound_quic: Option<SocketAddr>,
) -> Option<String> {
    resolve_bound_endpoint("quic", overlay, magic_dns, bound_quic)
}

/// Refuse, before anything is minted, a link or QR that cannot work: `--host`
/// names a wss endpoint, so it needs a bound wss listener behind it, and
/// `--qr` needs a link at all.
pub(super) fn link_refusal(
    host: Option<&PairHost>,
    qr: bool,
    live: &LiveListeners,
    server_url: Option<&str>,
) -> Option<String> {
    if host.is_some() && live.wss.is_none() {
        return Some(
            "--host names the WebSocket endpoint the connect link carries, but the server has \
             no wss listener bound, so the link could not connect; none was minted.\n  \
             restart the server with `--listen HOST:PORT` (`PHUX_WS_ADDR`), or drop --host \
             and --qr to mint a credential for its other listeners"
                .to_owned(),
        );
    }
    if qr && server_url.is_none() {
        let state = live.wss.as_deref().map_or_else(
            || "not bound".to_owned(),
            |addr| format!("bound to {addr}, which a device cannot dial"),
        );
        return Some(format!(
            "--qr needs a connect link, and the server's wss listener is {state}; \
             none was minted.\n  \
             pass --host HOST:PORT naming how the device reaches the server, or bind a \
             reachable wss listener (`--listen`, or an overlay address)"
        ));
    }
    None
}

/// Every server name this pairing run advertises, in SAN / `ServerName`
/// form: the link host (via [`WsTarget::parse`], the dialer's own parser),
/// the `quic` endpoint's host, and each overlay address. An unparseable
/// endpoint contributes nothing.
pub(super) fn advertised_names(
    server_url: Option<&str>,
    quic_endpoint: Option<&str>,
    overlay: &[IpAddr],
) -> Vec<String> {
    use phux_dial::ws::WsTarget;

    let mut names: Vec<String> = server_url
        .and_then(|url| WsTarget::parse(url).ok())
        .map(|target| target.server_name)
        .into_iter()
        .collect();
    let quic_host = quic_endpoint
        .and_then(|endpoint| endpoint.strip_prefix("quic://"))
        .and_then(|authority| authority.rsplit_once(':'))
        .map(|(host, _)| host.trim_matches(['[', ']']).to_owned())
        .filter(|host| !host.is_empty());
    if let Some(host) = quic_host
        && !names.contains(&host)
    {
        names.push(host);
    }
    for addr in overlay {
        let name = phux_server::transport::tls::san_name(*addr);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

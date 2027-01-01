//! WebSocket upgrade authorization: bearer and browser credentials, origins, and refusal warnings.

use std::io;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Instant;

use tokio::net::TcpStream;
use tokio_rustls::LazyConfigAcceptor;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

use super::tls::Browsers;
use super::{
    HANDSHAKE_DEADLINE, ServerStream, WS_REJECTION_WARN_INTERVAL, WsAcceptStage, ws_accept_error,
};

#[derive(Debug)]
pub(super) struct PeerRejectionWarnLimiter {
    last_warning: Option<Instant>,
    pub(super) suppressed: u64,
}

impl PeerRejectionWarnLimiter {
    pub(super) const fn new() -> Self {
        Self {
            last_warning: None,
            suppressed: 0,
        }
    }

    /// Warn on the first rejection, then at most once per interval, counting
    /// what was suppressed. One listener-wide counter keeps memory bounded.
    pub(super) fn observe(&mut self, now: Instant) -> PeerRejectionWarnDecision {
        let should_warn = self
            .last_warning
            .is_none_or(|last| now.saturating_duration_since(last) >= WS_REJECTION_WARN_INTERVAL);
        if should_warn {
            self.last_warning = Some(now);
            let suppressed = std::mem::take(&mut self.suppressed);
            PeerRejectionWarnDecision::Emit { suppressed }
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
            PeerRejectionWarnDecision::Suppress
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PeerRejectionWarnDecision {
    Suppress,
    Emit { suppressed: u64 },
}

/// One listener's peer refusals, logged at WARN at most once per
/// [`WS_REJECTION_WARN_INTERVAL`] with the count suppressed since, so an
/// unauthenticated peer cannot flood the log. Callers log every refusal at
/// DEBUG regardless.
#[derive(Debug)]
pub(crate) struct RefusalWarnings(Mutex<PeerRejectionWarnLimiter>);

impl RefusalWarnings {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(PeerRejectionWarnLimiter::new()))
    }

    /// Record one refusal; `Some(suppressed)` when a WARN is due now.
    pub(crate) fn due(&self) -> Option<u64> {
        let decision = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .observe(Instant::now());
        match decision {
            PeerRejectionWarnDecision::Suppress => None,
            PeerRejectionWarnDecision::Emit { suppressed } => Some(suppressed),
        }
    }
}

/// Verify either the native Authorization header or the browser's credential
/// subprotocol. Ambiguous carriers are refused before the HTTP upgrade. A guest
/// who comes for the first time brings a ticket beside the secret of their tab.
fn authorize_request(
    req: &Request,
    store: &crate::auth::ReloadingTokenStore,
) -> Option<crate::auth::AuthenticatedCredential> {
    let token = secret_bytes(request_token(req)?)?;
    match browser_auth_protocols(req)? {
        Offered { ticket: None, .. } => store.authenticate_browser(&token),
        // A program has no tab, and enrolls instead.
        Offered { bearer: None, .. } => None,
        Offered {
            ticket: Some(ticket),
            ..
        } => store.trade_guest_ticket(&secret_bytes(ticket)?, &token),
    }
}

fn secret_bytes(hex: &str) -> Option<Vec<u8>> {
    (hex.len() == crate::auth::TOKEN_LEN * 2).then(|| hex::decode(hex).ok())?
}

/// What an admitted upgrade carries: the connection's credential (the
/// workload's under workload mTLS, else the bearer's), then the bearer.
pub(super) type Admitted = (
    crate::auth::AuthenticatedCredential,
    crate::auth::AuthenticatedCredential,
);

/// Admit a WebSocket upgrade: the pairing token first, then, with a workload
/// CA, the client certificate through the registry's current generation.
/// A share link needs no certificate and stays the connection's credential
/// beside one, so the engine mints only its view-only grant. So does a guest's
/// tab, which the list of guests has to know.
/// Every refusal is the same 401 (`docs/remote.md#who-can-connect`).
pub(super) fn admit_upgrade(
    req: &Request,
    store: &crate::auth::ReloadingTokenStore,
    workload: Option<(&crate::workload::ReloadingWorkloadRegistry, Option<&[u8]>)>,
) -> Option<Admitted> {
    let mut bearer = authorize_request(req, store)?;
    let admitted = match workload {
        _ if crate::auth::is_guest_tab(&bearer) => {
            let (registry, _) = workload?;
            let tab = crate::workload::tickets::tab_of(registry.path(), &bearer.id)?;
            bearer.subject = Some(tab.subject);
            (bearer.clone(), bearer)
        }
        Some((registry, leaf)) if !crate::auth::is_share_link(&bearer) => registry
            .lookup_certificate(leaf?)
            .map(|workload| (workload, bearer))?,
        _ => (bearer.clone(), bearer),
    };
    store.record_seen(&admitted.1);
    Some(admitted)
}

/// Terminate TLS under [`HANDSHAKE_DEADLINE`], keeping the client's leaf
/// certificate, if it sent one, for the workload registry lookup.
pub(super) async fn tls_handshake(
    acceptor: &tokio_rustls::TlsAcceptor,
    browsers: Option<&Browsers>,
    tcp: TcpStream,
    source_ip: IpAddr,
) -> io::Result<(
    ServerStream,
    Option<rustls::pki_types::CertificateDer<'static>>,
)> {
    let tls = tokio::time::timeout(HANDSHAKE_DEADLINE, shakes_hands(acceptor, browsers, tcp))
        .await
        .map_err(|_| {
            tracing::debug!(%source_ip, "WebSocket TLS handshake timed out");
            ws_accept_error(WsAcceptStage::TlsHandshake, source_ip)
        })?
        .map_err(|err| {
            tracing::debug!(%source_ip, error = %err, "WebSocket TLS handshake failed");
            ws_accept_error(WsAcceptStage::TlsHandshake, source_ip)
        })?;
    let leaf = peer_leaf_certificate(&tls);
    Ok((ServerStream::Right(Box::new(tls)), leaf))
}

/// The handshake, with the certificate for browsers when a browser asks for its
/// name, and as without that one for everybody else.
async fn shakes_hands(
    acceptor: &tokio_rustls::TlsAcceptor,
    browsers: Option<&Browsers>,
    tcp: TcpStream,
) -> io::Result<tokio_rustls::server::TlsStream<TcpStream>> {
    let Some(browsers) = browsers else {
        return acceptor.accept(tcp).await;
    };
    let start = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp).await?;
    let config = browsers.config_for(&start.client_hello());
    let config = config.unwrap_or_else(|| std::sync::Arc::clone(acceptor.config()));
    start.into_stream(config).await
}

/// The leaf certificate a TLS client presented (chain already verified).
fn peer_leaf_certificate(
    tls: &tokio_rustls::server::TlsStream<TcpStream>,
) -> Option<rustls::pki_types::CertificateDer<'static>> {
    tls.get_ref()
        .1
        .peer_certificates()?
        .first()
        .map(|leaf| leaf.clone().into_owned())
}

fn request_token(req: &Request) -> Option<&str> {
    let Offered {
        application: browser_protocol,
        bearer: browser_token,
        ..
    } = browser_auth_protocols(req)?;
    let mut headers = req.headers().get_all("authorization").iter();
    let header = headers.next();
    if headers.next().is_some() || (header.is_some() && browser_token.is_some()) {
        return None;
    }
    match header {
        Some(header) => {
            let header = header.to_str().ok()?;
            Some(
                header
                    .strip_prefix("Bearer ")
                    .or_else(|| header.strip_prefix("bearer "))?
                    .trim(),
            )
        }
        None if browser_protocol => browser_token,
        None => None,
    }
}

/// What a browser puts into the subprotocols, the only header a page can fill.
#[derive(Default)]
struct Offered<'a> {
    /// `phux.v1`, which is the only one that is ever answered.
    application: bool,
    bearer: Option<&'a str>,
    ticket: Option<&'a str>,
}

/// Parse the small browser auth vocabulary without copying credential bytes.
/// `None` when one of them comes twice.
fn browser_auth_protocols(req: &Request) -> Option<Offered<'_>> {
    let mut offered = Offered::default();
    for header in req.headers().get_all("sec-websocket-protocol") {
        for protocol in header.to_str().ok()?.split(',').map(str::trim) {
            let came_twice = if protocol == "phux.v1" {
                std::mem::replace(&mut offered.application, true)
            } else if let Some(token) = protocol.strip_prefix("phux.bearer.") {
                offered.bearer.replace(token).is_some()
            } else if let Some(ticket) = protocol.strip_prefix("phux.ticket.") {
                offered.ticket.replace(ticket).is_some()
            } else {
                false
            };
            if came_twice {
                return None;
            }
        }
    }
    Some(offered)
}

/// Select only the public application protocol. Never echo the auth carrier.
pub(super) fn select_ws_protocol(req: &Request, mut response: Response) -> Response {
    if browser_auth_protocols(req).is_some_and(|offered| offered.application) {
        response.headers_mut().insert(
            "sec-websocket-protocol",
            tokio_tungstenite::tungstenite::http::HeaderValue::from_static("phux.v1"),
        );
    }
    response
}

/// A browser asking for paired authentication must not accidentally establish
/// an anonymous connection when the listener has no authority store, and a
/// page from an origin the listener does not admit is refused outright.
#[allow(
    clippy::result_large_err,
    reason = "tungstenite fixes the HTTP upgrade callback error type"
)]
pub(super) fn anonymous_ws_upgrade(
    req: &Request,
    response: Response,
    origins: &AllowedOrigins,
) -> Result<Response, ErrorResponse> {
    if !origins.admits_request(req) {
        return Err(forbidden_origin_response());
    }
    match browser_auth_protocols(req) {
        Some(Offered {
            bearer: None,
            ticket: None,
            ..
        }) => Ok(select_ws_protocol(req, response)),
        _ => Err(unauthorized_response()),
    }
}

/// Browser origins the anonymous WebSocket listener admits.
///
/// Browsers attach `Origin` to every WebSocket handshake but do not hold it
/// to the same-origin policy, so without this any web page the user visits
/// could open `ws://127.0.0.1:PORT` and drive a shell (cross-site WebSocket
/// hijacking). A request with no `Origin` (a native client) or a loopback one
/// (a locally served page) is admitted, plus whatever
/// `PHUX_WS_ALLOWED_ORIGINS` names: a comma-separated list of exact origins,
/// or `*` for a listener fronted by a proxy that checks origins itself.
/// `null` (sandboxed frames, `file:` pages) is never loopback.
///
/// A machine policy's `websocket-origins` pins the list instead: only those
/// origins, no loopback pages and no `PHUX_WS_ALLOWED_ORIGINS`, enforced on
/// token-gated listeners too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AllowedOrigins {
    any: bool,
    exact: Vec<String>,
    pinned: bool,
}

impl AllowedOrigins {
    /// Parse `PHUX_WS_ALLOWED_ORIGINS`; unset admits loopback origins only.
    #[must_use]
    pub(crate) fn parse(raw: Option<&str>) -> Self {
        let mut origins = Self::default();
        for entry in raw.unwrap_or_default().split(',').map(str::trim) {
            if entry == "*" {
                origins.any = true;
            } else if !entry.is_empty() {
                origins
                    .exact
                    .push(entry.trim_end_matches('/').to_ascii_lowercase());
            }
        }
        origins
    }

    /// Exactly `origins`, as a machine policy pins them; `[]` admits no page.
    #[must_use]
    pub(crate) fn pinned(origins: &[String]) -> Self {
        let mut pinned = Self::parse(Some(&origins.join(",")));
        pinned.any = false;
        pinned.pinned = true;
        pinned
    }

    /// The origins the server's environment and machine policy admit.
    #[must_use]
    pub(crate) fn for_env(env: &crate::runtime::ServerEnv) -> Self {
        env.ws_origins_pinned.as_deref().map_or_else(
            || Self::parse(env.ws_allowed_origins.as_deref()),
            Self::pinned,
        )
    }

    fn admits_request(&self, req: &Request) -> bool {
        let mut values = req.headers().get_all("origin").iter();
        let Some(value) = values.next() else {
            return true;
        };
        if values.next().is_some() {
            return false;
        }
        value.to_str().is_ok_and(|origin| self.admits(origin))
    }

    pub(super) fn admits(&self, origin: &str) -> bool {
        let origin = origin.trim().to_ascii_lowercase();
        self.exact.contains(&origin) || (!self.pinned && (self.any || is_loopback_origin(&origin)))
    }

    /// A token-gated listener refuses a page outside a pinned list; without
    /// a pin it leaves browsers to the token.
    pub(super) fn refuses_pinned(&self, req: &Request) -> Option<ErrorResponse> {
        (self.pinned && !self.admits_request(req)).then(forbidden_origin_response)
    }
}

/// Whether a serialized origin (`scheme://host[:port]`) names this machine.
fn is_loopback_origin(origin: &str) -> bool {
    let Some(rest) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    if rest.contains(['/', '@', '?', '#']) {
        return false;
    }
    let host = match rest.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((host, tail)) if tail.is_empty() || tail.starts_with(':') => host,
            _ => return false,
        },
        None => rest.split_once(':').map_or(rest, |(host, _)| host),
    };
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The HTTP 403 for a browser page from an origin the listener refuses.
fn forbidden_origin_response() -> ErrorResponse {
    use tokio_tungstenite::tungstenite::http::StatusCode;
    let mut resp = ErrorResponse::new(Some("origin not allowed".to_owned()));
    *resp.status_mut() = StatusCode::FORBIDDEN;
    resp
}

/// The generic HTTP 401 for any pairing failure, leaking nothing about which
/// check failed.
pub(super) fn unauthorized_response() -> ErrorResponse {
    use tokio_tungstenite::tungstenite::http::StatusCode;
    let mut resp = ErrorResponse::new(Some("missing or invalid pairing token".to_owned()));
    *resp.status_mut() = StatusCode::UNAUTHORIZED;
    resp
}

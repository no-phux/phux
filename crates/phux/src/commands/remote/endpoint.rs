//! The transport a `[[remote]]` endpoint URI names.

use phux_client_runtime::pairing::redact_uri;

/// The transport a validated endpoint names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Endpoint {
    /// `quic://HOST:PORT`, carrying the `HOST:PORT` the QUIC dialer wants.
    Quic(String),
    /// `ws://` or `wss://`, carrying the URL unchanged.
    Ws(String),
    /// `ssh://HOST`, carrying the destination `ssh` takes for it.
    Ssh(String),
    /// `iroh://ENDPOINT-ID`, carrying the id (64 lowercase hex digits).
    Iroh(String),
}

impl Endpoint {
    /// Classify a registry endpoint URI, so `phux host add` rejects a typo up
    /// front.
    pub(crate) fn parse(endpoint: &str) -> Result<Self, String> {
        let trimmed = endpoint.trim();
        if let Some(rest) = trimmed.strip_prefix("quic://") {
            if rest.is_empty() || !rest.contains(':') {
                return Err(
                    "quic:// endpoint needs HOST:PORT (e.g. quic://mini.tailnet.ts.net:8788)"
                        .to_owned(),
                );
            }
            return Ok(Self::Quic(rest.to_owned()));
        }
        if trimmed.starts_with("wss://") || trimmed.starts_with("ws://") {
            return Ok(Self::Ws(trimmed.to_owned()));
        }
        if let Some(rest) = trimmed.strip_prefix("ssh://") {
            return crate::commands::enroll::uri_destination(rest).map(Self::Ssh);
        }
        if let Some(rest) = trimmed.strip_prefix(phux_client_runtime::target::IROH_SCHEME) {
            return phux_client_runtime::target::iroh_endpoint_id(rest)
                .map(Self::Iroh)
                .ok_or_else(|| {
                    "iroh:// endpoint needs the server's endpoint id (64 hex digits)".to_owned()
                });
        }
        Err(format!(
            "remote endpoint {} must start with quic://, wss://, ws://, ssh://, or iroh://",
            crate::output::quoted(redact_uri(trimmed))
        ))
    }

    /// Whether this transport authenticates with a pairing token and a leaf
    /// pin. `ssh://` does not: it rides the operator's existing ssh trust.
    /// `iroh://` pins the server's CA instead, keyed by its endpoint id.
    pub(super) const fn needs_pairing(&self) -> bool {
        matches!(self, Self::Quic(_) | Self::Ws(_))
    }

    /// The endpoint id of an `iroh://` endpoint.
    pub(crate) fn iroh_id(endpoint: &str) -> Option<String> {
        match Self::parse(endpoint) {
            Ok(Self::Iroh(id)) => Some(id),
            _ => None,
        }
    }
}

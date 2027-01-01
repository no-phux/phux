//! What a connect link says: where the server is, its pins and the token.

use phux_client_runtime::pairing::{CONNECT_URI_PREFIX, LEGACY_CONNECT_URI_PREFIX};

use super::percent_encode;

/// Build the one-tap link. `url`, `token`, and `fingerprint` are query-safe
/// as-is; only the free-form `name` is percent-encoded.
#[cfg(test)]
pub(super) fn build_connect_link(
    url: &str,
    quic: Option<&str>,
    name: Option<&str>,
    fingerprint: Option<&str>,
    token: &str,
) -> String {
    build_connect_link_pinned(
        url,
        quic,
        name,
        ServerPins {
            leaf: fingerprint,
            authority: None,
            enrollment: None,
        },
        token,
    )
}

/// What a link pins: the leaf fingerprint (`fp`) and, when the server's
/// certificate chains to its workload CA, that CA (`ca`, ADR-0153).
///
/// A link may also carry a single-use enrollment ticket (`enroll`, ADR-0154).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ServerPins<'a> {
    pub(super) leaf: Option<&'a str>,
    pub(super) authority: Option<&'a str>,
    pub(super) enrollment: Option<&'a str>,
}

/// [`build_connect_link`] carrying `ca=` after `fp=` when the server presents
/// its CA. A consumer that predates `ca` ignores it and pins the leaf.
pub(super) fn build_connect_link_pinned(
    url: &str,
    quic: Option<&str>,
    name: Option<&str>,
    pins: ServerPins<'_>,
    token: &str,
) -> String {
    let mut link = format!("{CONNECT_URI_PREFIX}?url={url}");
    if let Some(quic) = quic {
        link.push_str("&quic=");
        link.push_str(quic);
    }
    push_link_credentials(&mut link, name, pins, token);
    link
}

/// Build a relay link: the relay's `quic://` endpoint, the route
/// it is dialed with as `sni`, the relay's pin, and the server's token.
pub(super) fn build_relay_connect_link(
    relay: &str,
    route: &str,
    name: Option<&str>,
    pins: ServerPins<'_>,
    token: &str,
) -> String {
    let mut link = format!("{CONNECT_URI_PREFIX}?quic=quic://{relay}&sni={route}");
    // `fp` pins the relay, which terminates the outer TLS; `ca`
    // pins the server, which the end-to-end session inside verifies.
    push_link_credentials(&mut link, name, pins, token);
    link
}

/// Append the fields every link ends with, in the documented order. The
/// secrets (`enroll`, `token`) go after `#`: a browser never sends the
/// fragment, so a link opened on the web page leaves them on the device.
pub(super) fn push_link_credentials(
    link: &mut String,
    name: Option<&str>,
    pins: ServerPins<'_>,
    token: &str,
) {
    if let Some(name) = name {
        link.push_str("&name=");
        link.push_str(&percent_encode(name));
    }
    if let Some(fp) = pins.leaf {
        link.push_str("&fp=");
        link.push_str(fp);
    }
    if let Some(ca) = pins.authority {
        link.push_str("&ca=");
        link.push_str(ca);
    }
    link.push('#');
    if let Some(ticket) = pins.enrollment {
        link.push_str("enroll=");
        link.push_str(ticket);
        link.push('&');
    }
    link.push_str("token=");
    link.push_str(token);
}

/// Respell an https connect link with [`LEGACY_CONNECT_URI_PREFIX`], carrying
/// the query and fragment byte-for-byte. `None` for anything else.
pub(super) fn legacy_connect_link(link: &str) -> Option<String> {
    link.strip_prefix(CONNECT_URI_PREFIX)
        .map(|query| format!("{LEGACY_CONNECT_URI_PREFIX}{query}"))
}

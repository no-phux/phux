//! The endpoint a phone dials and the pins pairing gave it, checked before
//! anything connects.

use std::net::Ipv4Addr;

use phux_client_runtime::Target;

pub(super) fn is_hex_secret(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn validate_pin(pin: &str) -> Result<(), String> {
    let hex = compact_pin(pin);
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("A certificate pin must be a SHA-256 fingerprint (64 hex digits).".into());
    }
    Ok(())
}

pub(super) fn compact_pin(pin: &str) -> String {
    pin.replace(':', "")
        .replace(char::is_whitespace, "")
        .to_ascii_lowercase()
}

pub(super) fn is_loopback(url: &url::Url) -> Result<bool, String> {
    Ok(match url.host().ok_or("The endpoint needs a host.")? {
        url::Host::Domain("localhost") => true,
        // `quic://` is not a special URL scheme, so its IPv4 host parses
        // as an opaque domain rather than an address.
        url::Host::Domain(host) => host.parse().is_ok_and(|ip: Ipv4Addr| ip.is_loopback()),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    })
}

pub(super) fn parse_endpoint(raw: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(raw).map_err(|_| "Enter a quic://, wss:// or iroh:// endpoint.")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(
            "Credentials, query strings and fragments must not be embedded in the endpoint.".into(),
        );
    }
    Ok(url)
}

pub(super) fn endpoint_target(url: &url::Url) -> Result<Target, String> {
    match url.scheme() {
        "quic" if url.path().is_empty() || url.path() == "/" => {
            let host = url.host().ok_or("The endpoint needs a host.")?;
            Ok(Target::quic(format!(
                "{host}:{}",
                url.port().unwrap_or(8788)
            )))
        }
        "wss" | "ws" => Ok(Target::ws(url.as_str())),
        "iroh" if url.port().is_none() && (url.path().is_empty() || url.path() == "/") => {
            let host = url.host_str().ok_or("The endpoint needs a host.")?;
            let id = phux_client_runtime::target::iroh_endpoint_id(host)
                .ok_or("An iroh:// endpoint names the server's key: 64 hexadecimal digits.")?;
            Ok(Target::iroh(id, None))
        }
        _ => Err(
            "Use quic://, wss:// or iroh://; plaintext ws:// is allowed only on loopback.".into(),
        ),
    }
}

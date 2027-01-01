//! Host-originated background push (ADR-0155).
//!
//! A suspended phone registers a *push grant* under `phux.push/v1/<device>`
//! ([background push](../../../docs/protocol-files.md#background-push)):
//! its gateway, a bearer that gateway minted, and the id the phone knows this
//! server by. When an agent asks (or turns `blocked` on screen evidence), a
//! held action waits, or an opted-in turn finishes, and the grant's writing
//! connection is gone, the server posts a content-free notice to the gateway,
//! which forwards it to APNs. The server never holds APNs credentials, the
//! gateway never sees terminal bytes, and a still-connected phone gets
//! nothing.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// One round trip to the gateway, connect included.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const MIN_GRANT_BYTES: usize = 16;
const MAX_GRANT_BYTES: usize = 256;
const MAX_HOST_BYTES: usize = 128;
const MAX_GATEWAY_BYTES: usize = 512;

/// The value a device writes under its grant key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GrantValue {
    /// Where to post: `https://...`, or `http://` on loopback only.
    pub(crate) gateway: String,
    /// The bearer secret the gateway minted for this device.
    pub(crate) grant: String,
    /// The id the device knows this server by; echoed so a tap routes.
    pub(crate) host: String,
    /// Opt-in: also push when an agent finishes. Absent means no, so a
    /// grant written before the field existed still parses.
    #[serde(default)]
    pub(crate) finished: bool,
}

/// It holds a secret, so it is never printed.
impl std::fmt::Debug for GrantValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GrantValue(..)")
    }
}

/// Parse and bound a grant value; a refusal names what is wrong.
pub(crate) fn parse_grant(value: &[u8]) -> Result<GrantValue, String> {
    // What serde says can have a part of the secret.
    let grant: GrantValue = serde_json::from_slice(value)
        .map_err(|_| "push grant is not a JSON object with gateway, grant and host".to_owned())?;
    if grant.grant.len() < MIN_GRANT_BYTES || grant.grant.len() > MAX_GRANT_BYTES {
        return Err(format!(
            "push grant secret must be {MIN_GRANT_BYTES}..={MAX_GRANT_BYTES} bytes"
        ));
    }
    if !grant
        .grant
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("push grant secret must be URL-safe ASCII".to_owned());
    }
    if grant.host.is_empty() || grant.host.len() > MAX_HOST_BYTES {
        return Err(format!(
            "push grant host must be 1..={MAX_HOST_BYTES} bytes"
        ));
    }
    if grant.gateway.len() > MAX_GATEWAY_BYTES {
        return Err(format!(
            "push gateway must be at most {MAX_GATEWAY_BYTES} bytes"
        ));
    }
    Gateway::parse(&grant.gateway)?;
    Ok(grant)
}

/// A gateway URL, reduced to what one POST needs.
#[derive(Debug, PartialEq, Eq)]
struct Gateway {
    tls: bool,
    host: String,
    port: u16,
    path: String,
}

impl Gateway {
    /// `https://host[:port][/path]`, or `http://` when the host is loopback
    /// (a local gateway under test). No userinfo, no empty host.
    fn parse(url: &str) -> Result<Self, String> {
        // It goes into the head of the request as it is.
        if !url.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("push gateway URL has a space or a control character".to_owned());
        }
        let (tls, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err("push gateway must be an https:// URL".to_owned());
        };
        let (authority, path) = rest
            .find('/')
            .map_or((rest, "/"), |at| (&rest[..at], &rest[at..]));
        if authority.is_empty() || authority.contains('@') {
            return Err("push gateway URL has no usable host".to_owned());
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, after) = bracketed
                .split_once(']')
                .ok_or_else(|| "push gateway URL has an unclosed IPv6 host".to_owned())?;
            (host, after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let port = match port {
            Some(port) => port
                .parse::<u16>()
                .map_err(|_| "push gateway URL has an invalid port".to_owned())?,
            None if tls => 443,
            None => 80,
        };
        if host.is_empty() {
            return Err("push gateway URL has no usable host".to_owned());
        }
        if !tls && !matches!(host, "127.0.0.1" | "::1" | "localhost") {
            return Err("push gateway must be https (http is allowed only on loopback)".to_owned());
        }
        Ok(Self {
            tls,
            host: host.to_owned(),
            port,
            path: path.to_owned(),
        })
    }
}

/// One `POST` of `body` to the grant's gateway; the HTTP status on success.
async fn post_json(target: &GrantValue, body: &serde_json::Value) -> Result<u16, String> {
    let gateway = Gateway::parse(&target.gateway)?;
    let body = body.to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {grant}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\n\
         User-Agent: phux-server/{version}\r\nConnection: close\r\n\r\n{body}",
        path = gateway.path,
        host = gateway.host,
        grant = target.grant,
        len = body.len(),
        version = env!("CARGO_PKG_VERSION"),
    );
    tokio::time::timeout(SEND_TIMEOUT, async {
        let tcp = phux_dial::network::tcp("push", &gateway.host, gateway.port)
            .await
            .map_err(|err| format!("connect {}:{}: {err}", gateway.host, gateway.port))?;
        if gateway.tls {
            let name = rustls::pki_types::ServerName::try_from(gateway.host.clone())
                .map_err(|err| format!("gateway host is not a valid TLS name: {err}"))?;
            let mut tls = connector()?
                .connect(name, tcp)
                .await
                .map_err(|err| format!("TLS to {}: {err}", gateway.host))?;
            exchange(&mut tls, &request).await
        } else {
            let mut tcp = tcp;
            exchange(&mut tcp, &request).await
        }
    })
    .await
    .map_err(|_| {
        format!(
            "no reply from {} within {}s",
            gateway.host,
            SEND_TIMEOUT.as_secs()
        )
    })?
}

fn connector() -> Result<tokio_rustls::TlsConnector, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(phux_dial::tls::provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|err| format!("build TLS client config: {err}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
}

/// Write `request`, read the status line, and return its code.
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    request: &str,
) -> Result<u16, String> {
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| format!("write: {err}"))?;
    let mut head = Vec::with_capacity(256);
    let mut buf = [0u8; 256];
    while !head.windows(2).any(|w| w == b"\r\n") {
        let n = stream
            .read(&mut buf)
            .await
            .map_err(|err| format!("read: {err}"))?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > 4096 {
            break;
        }
    }
    let line = String::from_utf8_lossy(&head);
    let line = line.lines().next().unwrap_or_default();
    let status = line
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.get(2..5))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("not an HTTP status line: {line:?}"))?;
    Ok(status)
}

pub(crate) mod live;

#[cfg(test)]
mod tests;

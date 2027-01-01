//! Hub-mode satellite table and outbound links (ADR-0007).
//!
//! A hub validates every enabled `[[satellites]]` entry into a
//! [`SatelliteTarget`] plus its ADR-0038 auth material, keyed by the
//! [`SatelliteHost`] that tags `ResourceId::Satellite` on the wire. [`link`]
//! dials each satellite. An `inbound://` one is never dialed: it dials the hub,
//! which adopts the connection (`hub::adopt`, ADR-0182).

pub mod adopt;
pub mod computers;
pub mod link;
pub mod links;
pub mod way;

use std::collections::BTreeMap;
use std::path::PathBuf;

use phux_config::SatelliteConfigEntry;
use phux_protocol::ids::SatelliteHost;
use phux_protocol::text::quoted;

use crate::runtime::listeners::BESIDE;

/// A satellite endpoint parsed into its transport scheme: the server's own
/// listener transports plus SSH-stdio (`ssh://`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SatelliteTarget {
    /// `quic://host:port` — QUIC dial target (ADR-0007).
    Quic {
        /// Hostname, IPv4, or bracketed IPv6 literal.
        host: String,
        /// UDP port (1-65535).
        port: u16,
    },
    /// `ws://...` — plaintext WebSocket dial URL (loopback dev only).
    Ws {
        /// The full endpoint URL as configured.
        url: String,
    },
    /// `wss://...` — TLS WebSocket dial URL.
    Wss {
        /// The full endpoint URL as configured.
        url: String,
    },
    /// `ssh://[user@]host[:port]`. The fields become `ssh` argv (never a
    /// shell), so they are charset-validated at parse time and fail the hub
    /// table at startup.
    Ssh {
        /// Login user (`-l`), if the endpoint named one.
        user: Option<String>,
        /// Hostname, IP literal (IPv6 stored unbracketed), or `ssh_config`
        /// alias.
        host: String,
        /// SSH port (`-p`); `None` defers to ssh's own config.
        port: Option<u16>,
    },
    /// `inbound://` — the satellite dials this hub with the credential a
    /// `phux host ticket` enrolled (ADR-0182); the hub never dials it.
    Inbound,
}

/// The endpoint of an `inbound://` satellite, exactly.
pub const INBOUND_ENDPOINT: &str = "inbound://";

/// Whether a `[[satellites]]` endpoint names an `inbound://` satellite, one
/// whose link this hub adopts instead of dialing.
#[must_use]
pub fn is_inbound_endpoint(endpoint: &str) -> bool {
    endpoint.trim() == INBOUND_ENDPOINT
}

impl core::fmt::Display for SatelliteTarget {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Quic { host, port } => write!(f, "quic://{host}:{port}"),
            Self::Ws { url } | Self::Wss { url } => f.write_str(url),
            Self::Ssh { user, host, port } => write_ssh_uri(f, user.as_deref(), host, *port),
            Self::Inbound => f.write_str(INBOUND_ENDPOINT),
        }
    }
}

/// `ssh://[user@]host[:port]`, re-bracketing an IPv6 host so it is a valid URI.
pub(crate) fn write_ssh_uri(
    f: &mut core::fmt::Formatter<'_>,
    user: Option<&str>,
    host: &str,
    port: Option<u16>,
) -> core::fmt::Result {
    f.write_str("ssh://")?;
    if let Some(user) = user {
        write!(f, "{user}@")?;
    }
    if host.contains(':') {
        write!(f, "[{host}]")?;
    } else {
        f.write_str(host)?;
    }
    if let Some(port) = port {
        write!(f, ":{port}")?;
    }
    Ok(())
}

/// Errors produced while building a `HubTable` from the registry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HubTableError {
    /// An endpoint URI could not be parsed.
    #[error(
        "satellite {}: malformed endpoint {}: {reason}",
        quoted(name),
        quoted(endpoint)
    )]
    MalformedEndpoint {
        /// Hub-local satellite name of the offending entry.
        name: String,
        /// The endpoint string as configured.
        endpoint: String,
        /// Why it did not parse.
        reason: String,
    },

    /// A client certificate without its key, or a relative path.
    #[error("satellite {}: {reason}", quoted(name))]
    ClientIdentity {
        /// Hub-local satellite name of the offending entry.
        name: String,
        /// What is wrong with the pair.
        reason: String,
    },

    /// Two registry entries share a name (disabled ones included).
    #[error("duplicate satellite name {} in registry", quoted(name))]
    DuplicateName {
        /// The name that appears more than once.
        name: String,
    },
}

/// One validated hub-table entry: dial target plus ADR-0038 auth material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubEntry {
    /// The endpoint parsed into its transport scheme.
    pub target: SatelliteTarget,
    /// Pairing-token file, re-read every attempt. `None` dials only on
    /// loopback (`link::plan_link` fails closed otherwise).
    pub token_file: Option<PathBuf>,
    /// SHA-256 pin of the satellite's TLS leaf; required unless loopback.
    pub cert_fingerprint: Option<String>,
    /// Enrolled client certificate and key the link presents, for a
    /// satellite in `paired` mode; `None` sends no client certificate.
    pub client_identity: Option<(PathBuf, PathBuf)>,
}

impl HubEntry {
    /// Where a 2.0 server listens there while a 1.x one has the port. Only
    /// with a pin, which that server's certificate must match too.
    #[must_use]
    pub fn beside_old(&self) -> Option<Self> {
        self.cert_fingerprint.as_ref()?;
        let target = match &self.target {
            SatelliteTarget::Quic { host, port } => SatelliteTarget::Quic {
                host: host.clone(),
                port: port.checked_add(BESIDE)?,
            },
            SatelliteTarget::Wss { url } => {
                let authority = url.strip_prefix("wss://")?.split('/').next()?;
                let (host, port) = authority.rsplit_once(':')?;
                let further = port.parse::<u16>().ok()?.checked_add(BESIDE)?;
                let url = url.replacen(authority, &format!("{host}:{further}"), 1);
                SatelliteTarget::Wss { url }
            }
            _ => return None,
        };
        Some(Self {
            target,
            ..self.clone()
        })
    }
}

/// The validated satellite table, ordered for deterministic iteration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HubTable {
    entries: BTreeMap<SatelliteHost, HubEntry>,
}

impl HubTable {
    /// Build the table from the raw registry entries.
    ///
    /// Disabled entries are not validated (they must never block startup)
    /// but still count for duplicate names.
    pub fn from_registry(satellites: &[SatelliteConfigEntry]) -> Result<Self, HubTableError> {
        let mut entries = BTreeMap::new();
        let mut seen = std::collections::HashSet::new();
        for satellite in satellites {
            if !seen.insert(satellite.name.as_str()) {
                return Err(HubTableError::DuplicateName {
                    name: satellite.name.clone(),
                });
            }
            if !satellite.enabled {
                continue;
            }
            let target = parse_endpoint(&satellite.endpoint).map_err(|reason| {
                HubTableError::MalformedEndpoint {
                    name: satellite.name.clone(),
                    endpoint: satellite.endpoint.clone(),
                    reason,
                }
            })?;
            let client_identity =
                satellite
                    .client_identity()
                    .map_err(|reason| HubTableError::ClientIdentity {
                        name: satellite.name.clone(),
                        reason,
                    })?;
            entries.insert(
                SatelliteHost::new(satellite.name.clone()),
                HubEntry {
                    target,
                    token_file: satellite.token_file.clone(),
                    cert_fingerprint: satellite.cert_fingerprint.clone(),
                    client_identity,
                },
            );
        }
        Ok(Self { entries })
    }

    /// Look up a satellite's validated entry by host token.
    #[must_use]
    pub fn get(&self, host: &SatelliteHost) -> Option<&HubEntry> {
        self.entries.get(host)
    }

    /// Iterate the table in deterministic (name) order.
    pub fn iter(&self) -> impl Iterator<Item = (&SatelliteHost, &HubEntry)> {
        self.entries.iter()
    }
}

/// Re-reads the `[[satellites]]` registry for a live hub reload. The binary
/// passes the same config load it starts from; errors are logged and the
/// running table is kept.
#[derive(Clone)]
pub struct SatelliteSource(std::sync::Arc<SatelliteReader>);

type SatelliteReader = dyn Fn() -> Result<Vec<SatelliteConfigEntry>, String> + Send + Sync;

impl SatelliteSource {
    /// What the person's config has, read anew each time.
    #[must_use]
    pub fn of_the_config() -> Self {
        Self::new(|| {
            let config = phux_config::loader::load().map_err(|why| why.to_string())?;
            Ok(config.satellites)
        })
    }

    /// Wrap the function a reload calls to re-read the registry.
    pub fn new(
        read: impl Fn() -> Result<Vec<SatelliteConfigEntry>, String> + Send + Sync + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(read))
    }

    /// What is registered now.
    ///
    /// # Errors
    ///
    /// Why the registry can't be read.
    pub fn read(&self) -> Result<Vec<SatelliteConfigEntry>, String> {
        (self.0)()
    }
}

impl core::fmt::Debug for SatelliteSource {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SatelliteSource(..)")
    }
}

/// Parse one endpoint URI into a [`SatelliteTarget`] by scheme (not a full
/// URL parser).
fn parse_endpoint(endpoint: &str) -> Result<SatelliteTarget, String> {
    if endpoint == INBOUND_ENDPOINT {
        return Ok(SatelliteTarget::Inbound);
    }
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return Err(
            "missing '<scheme>://' prefix (expected quic://, ws://, wss://, ssh://, or inbound://)"
                .to_owned(),
        );
    };
    if scheme.is_empty() {
        return Err("empty scheme before '://'".to_owned());
    }
    if rest.is_empty() {
        return Err(format!("empty host after '{scheme}://'"));
    }
    match scheme {
        "quic" => {
            // QUIC needs `host:port` (no default port); `rsplit_once` keeps
            // bracketed IPv6 intact.
            if rest.contains('/') {
                return Err("quic endpoint must be host:port with no path".to_owned());
            }
            let Some((host, port)) = rest.rsplit_once(':') else {
                return Err("quic endpoint requires an explicit port (quic://host:port)".to_owned());
            };
            if host.is_empty() {
                return Err("quic endpoint has an empty host".to_owned());
            }
            let port: u16 = port.parse().map_err(|_| {
                format!(
                    "quic endpoint port {} is not a valid port number",
                    quoted(port)
                )
            })?;
            if port == 0 {
                return Err("quic endpoint port must be non-zero".to_owned());
            }
            Ok(SatelliteTarget::Quic {
                host: host.to_owned(),
                port,
            })
        }
        "ws" | "wss" => {
            // WS keeps the whole URL; require a non-empty authority.
            let authority = rest.split('/').next().unwrap_or("");
            if authority.is_empty() {
                return Err(format!("{scheme} endpoint has an empty host"));
            }
            if scheme == "ws" {
                Ok(SatelliteTarget::Ws {
                    url: endpoint.to_owned(),
                })
            } else {
                Ok(SatelliteTarget::Wss {
                    url: endpoint.to_owned(),
                })
            }
        }
        "ssh" => parse_ssh_authority(rest),
        other => Err(format!(
            "unsupported scheme {} (expected quic://, ws://, wss://, ssh://, or inbound://)",
            quoted(other)
        )),
    }
}

/// Parse an `ssh://[user@]host[:port]` authority. Strict because the parts
/// become `ssh` argv: no path or query, allowlisted charsets, no leading
/// `-`, IPv6 bracketed in the URI and stored bare.
fn parse_ssh_authority(rest: &str) -> Result<SatelliteTarget, String> {
    if rest.contains('/') {
        return Err("ssh endpoint must be [user@]host[:port] with no path".to_owned());
    }
    let (user, host_port) = match rest.split_once('@') {
        Some((user, host_port)) => {
            validate_ssh_word(user, "user")?;
            (Some(user.to_owned()), host_port)
        }
        None => (None, rest),
    };
    let (host, port) = if let Some(inner) = host_port.strip_prefix('[') {
        // Bracketed IPv6 literal: `[::1]` or `[::1]:2222`.
        let Some((host, after)) = inner.split_once(']') else {
            return Err("ssh endpoint has an unclosed '[' in its host".to_owned());
        };
        if host.is_empty() {
            return Err("ssh endpoint has an empty host".to_owned());
        }
        if !host
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.' | '%'))
        {
            return Err(format!(
                "ssh endpoint IPv6 host {} has invalid characters",
                quoted(host)
            ));
        }
        match after.strip_prefix(':') {
            None if after.is_empty() => (host.to_owned(), None),
            None => {
                return Err(format!(
                    "ssh endpoint has trailing garbage after ']': {}",
                    quoted(after)
                ));
            }
            Some(port) => (host.to_owned(), Some(parse_ssh_port(port)?)),
        }
    } else if let Some((host, port)) = host_port.rsplit_once(':') {
        validate_ssh_word(host, "host")?;
        (host.to_owned(), Some(parse_ssh_port(port)?))
    } else {
        validate_ssh_word(host_port, "host")?;
        (host_port.to_owned(), None)
    };
    Ok(SatelliteTarget::Ssh { user, host, port })
}

/// Allowlist one `ssh` user or host token: `[A-Za-z0-9._-]`, non-empty, not
/// starting with `-`.
fn validate_ssh_word(word: &str, what: &str) -> Result<(), String> {
    if word.is_empty() {
        return Err(format!("ssh endpoint has an empty {what}"));
    }
    if word.starts_with('-') {
        return Err(format!(
            "ssh endpoint {what} {} must not start with '-'",
            quoted(word)
        ));
    }
    if let Some(bad) = word
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
    {
        return Err(format!(
            "ssh endpoint {what} {} has invalid character {}",
            quoted(word),
            quoted(bad)
        ));
    }
    Ok(())
}

/// Parse an explicit ssh port: 1-65535.
fn parse_ssh_port(port: &str) -> Result<u16, String> {
    let parsed: u16 = port.parse().map_err(|_| {
        format!(
            "ssh endpoint port {} is not a valid port number",
            quoted(port)
        )
    })?;
    if parsed == 0 {
        return Err("ssh endpoint port must be non-zero".to_owned());
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests;

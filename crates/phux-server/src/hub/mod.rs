//! Hub-mode satellite table and outbound links (ADR-0007).
//!
//! A hub validates every enabled `[[satellites]]` entry into a
//! [`SatelliteTarget`] plus its ADR-0038 auth material, keyed by the
//! [`SatelliteHost`] that tags `ResourceId::Satellite` on the wire. [`link`]
//! dials and supervises each satellite; [`relay`] routes frames over the
//! links, rewriting ids to the satellite's `Local` space and back. A
//! non-hub server never reads the registry (`resolve_hub_table`); a hub
//! re-reads it on the config-reload doorbell (`reload_satellites`). An
//! `inbound://` satellite is never dialed: it dials the hub, and its link
//! supervisor adopts the connection (`hub::adopt`, ADR-0182).

pub(crate) mod adopt;
pub mod link;
pub(crate) mod metadata_mirror;
pub mod operation_fence;
pub mod relay;
mod status;

pub use status::HUB_STATUS_KEY;
pub(crate) use status::publish_hub;
use std::collections::BTreeMap;
use std::path::PathBuf;

use phux_config::SatelliteConfigEntry;
use phux_protocol::ids::SatelliteHost;
use phux_protocol::text::quoted;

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
pub(crate) struct HubEntry {
    /// The endpoint parsed into its transport scheme.
    pub target: SatelliteTarget,
    /// Pairing-token file, re-read every attempt. `None` dials only on
    /// loopback ([`link::plan_link`] fails closed otherwise).
    pub token_file: Option<PathBuf>,
    /// SHA-256 pin of the satellite's TLS leaf; required unless loopback.
    pub cert_fingerprint: Option<String>,
    /// Enrolled client certificate and key the link presents, for a
    /// satellite in `paired` mode; `None` sends no client certificate.
    pub client_identity: Option<(PathBuf, PathBuf)>,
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
    pub(crate) fn from_registry(
        satellites: &[SatelliteConfigEntry],
    ) -> Result<Self, HubTableError> {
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

    /// Number of enabled, validated satellites in the table.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when no enabled satellites are configured.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up a satellite's validated entry by host token.
    #[must_use]
    pub(crate) fn get(&self, host: &SatelliteHost) -> Option<&HubEntry> {
        self.entries.get(host)
    }

    /// Iterate the table in deterministic (name) order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&SatelliteHost, &HubEntry)> {
        self.entries.iter()
    }

    /// What moving from `self` to `next` adds, removes, and changes. An
    /// entry whose endpoint or auth material differs is `changed` (its link
    /// redials); an identical entry appears nowhere (its link is untouched).
    #[must_use]
    pub(crate) fn diff(&self, next: &Self) -> TableDiff {
        let mut diff = TableDiff::default();
        for (host, entry) in &self.entries {
            match next.entries.get(host) {
                None => diff.removed.push(host.clone()),
                Some(new) if new != entry => diff.changed.push(host.clone()),
                Some(_) => {}
            }
        }
        diff.added = next
            .entries
            .keys()
            .filter(|host| !self.entries.contains_key(*host))
            .cloned()
            .collect();
        diff
    }
}

/// The link changes one registry reload makes, each list in name order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TableDiff {
    /// Newly enabled or registered satellites: dialed.
    pub added: Vec<SatelliteHost>,
    /// Disabled or forgotten satellites: their links stop.
    pub removed: Vec<SatelliteHost>,
    /// Satellites whose endpoint or auth material changed: redialed.
    pub changed: Vec<SatelliteHost>,
}

impl TableDiff {
    /// `true` when the reload changes no link.
    #[must_use]
    pub(crate) const fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

/// Re-reads the `[[satellites]]` registry for a live hub reload. The binary
/// passes the same config load it starts from; errors are logged and the
/// running table is kept.
#[derive(Clone)]
pub struct SatelliteSource(std::sync::Arc<SatelliteReader>);

type SatelliteReader = dyn Fn() -> Result<Vec<SatelliteConfigEntry>, String> + Send + Sync;

impl SatelliteSource {
    /// Wrap the function a reload calls to re-read the registry.
    pub fn new(
        read: impl Fn() -> Result<Vec<SatelliteConfigEntry>, String> + Send + Sync + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(read))
    }

    pub(crate) fn read(&self) -> Result<Vec<SatelliteConfigEntry>, String> {
        (self.0)()
    }

    /// Re-read and validate the registry the way a `--hub` startup will,
    /// without touching any running link.
    ///
    /// A file this image cannot read is not judged here: the reader is this
    /// image's config parser, which rejects keys newer than itself (a
    /// `[host]` table written by the CLI being upgraded to). The upgrade
    /// target's own `phux config check` probe decides whether it parses.
    pub(crate) fn validate(&self) -> Result<(), String> {
        let Ok(entries) = self.read() else {
            return Ok(());
        };
        HubTable::from_registry(&entries)
            .map(drop)
            .map_err(|err| err.to_string())
    }
}

impl core::fmt::Debug for SatelliteSource {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SatelliteSource(..)")
    }
}

/// Re-read the satellite registry and apply the difference: dial added
/// satellites, stop removed ones, redial changed ones, and leave every
/// other link, relay session, and local pane alone.
///
/// Rung by the `phux.config.reload/v1` doorbell. A no-op without a
/// [`SatelliteSource`]. A server that did not boot with `--hub` grows link
/// supervisors the first time the registry is non-empty, instead of waiting
/// for a restart. A registry that fails to read or validate keeps the
/// running table, and is the `Err`.
pub(crate) fn reload_satellites(state: &crate::state::SharedState) -> Result<(), String> {
    let Some(source) = state.with(|s| s.federation().source()) else {
        return Ok(());
    };
    let next = match source
        .read()
        .and_then(|entries| HubTable::from_registry(&entries).map_err(|err| err.to_string()))
    {
        Ok(next) => next,
        Err(error) => {
            tracing::warn!(
                %error,
                "hub: satellite registry reload failed; keeping the running satellites"
            );
            return Err(error);
        }
    };
    if !state.with(|s| s.federation().has_links()) {
        if next.is_empty() {
            return Ok(());
        }
        let ssh = state.with(|s| s.config().server_env.clone().ssh_program());
        let bootstrap = crate::runtime::apps::terminal::bootstrap_capabilities(state);
        if !state.with_mut(|s| s.federation_mut().ensure_links(ssh, bootstrap)) {
            tracing::warn!("hub: satellites are configured but this server cannot start links");
            return Err("satellites are configured but this server cannot start links".to_owned());
        }
        tracing::info!("hub: satellites configured; this server is now a hub");
        publish_hub(state);
    }
    let diff = state.with_mut(|s| {
        let diff = s.federation_mut().replace_table(next, state);
        for host in diff.removed.iter().chain(&diff.changed) {
            s.interrupt_satellite_host(host);
        }
        diff
    });
    log_reload(&diff);
    Ok(())
}

fn log_reload(diff: &TableDiff) {
    if diff.is_empty() {
        tracing::info!("hub: satellite registry reloaded; no link changed");
        return;
    }
    for host in &diff.added {
        tracing::info!(satellite = %host, "hub: satellite added by reload; dialing");
    }
    for host in &diff.removed {
        tracing::info!(satellite = %host, "hub: satellite removed by reload; link stopped");
    }
    for host in &diff.changed {
        tracing::info!(satellite = %host, "hub: satellite changed by reload; redialing");
    }
}

/// `Ok(None)` when not in hub mode (the registry is ignored entirely);
/// otherwise the validated [`HubTable`].
pub(crate) fn resolve_hub_table(
    hub: bool,
    satellites: &[SatelliteConfigEntry],
) -> Result<Option<HubTable>, HubTableError> {
    if !hub {
        return Ok(None);
    }
    HubTable::from_registry(satellites).map(Some)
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

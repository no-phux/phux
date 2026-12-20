//! Intersect device restrictions, including policies from different stores.
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

use super::{Feature, MachinePolicy, NetworkPlugin};

/// Transport names understood by this version.
pub const TRANSPORTS: &[&str] = &[
    "unix", "ws", "quic", "iroh", "overlay", "ssh", "relay", "forward", "push", "probe",
];

/// Optional device controls in the `network` table.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct NetworkRules {
    allow_transports: Option<Vec<String>>,
    deny_transports: Vec<String>,
    require_plugin: bool,
    plugin_paths: Option<Vec<PathBuf>>,
    plugin_sha256: Option<Vec<String>>,
    allow_relays: Option<Vec<SocketAddr>>,
    deny_relays: Vec<SocketAddr>,
    allow_hosts: Option<Vec<String>>,
    deny_hosts: Vec<String>,
    allow_egress: Option<Vec<IpNet>>,
    deny_egress: Vec<IpNet>,
    allow_ingress: Option<Vec<IpNet>>,
    deny_ingress: Vec<IpNet>,
    #[serde(flatten, skip_serializing)]
    pub(super) unknown: std::collections::BTreeMap<String, toml::Value>,
}

fn suffix(host: &str, pattern: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let suffix = pattern.trim_end_matches('.').to_ascii_lowercase();
    host.strip_suffix(&suffix)
        .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
}

fn excluded<T>(allowed: Option<&[T]>, matches: impl Fn(&T) -> bool) -> bool {
    allowed.is_some_and(|items| !items.iter().any(matches))
}

impl NetworkRules {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        let mut names = self
            .allow_transports
            .iter()
            .flatten()
            .chain(&self.deny_transports);
        if names.any(|s| !TRANSPORTS.contains(&s.as_str())) {
            return Err("unknown network transport");
        }
        for host in self.allow_hosts.iter().flatten().chain(&self.deny_hosts) {
            if host.trim_end_matches('.').split('.').any(|label| {
                label.is_empty()
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }) {
                return Err("network hostname rules require DNS suffixes");
            }
        }
        Ok(())
    }

    fn route(&self, transport: &str, plugin: Option<&NetworkPlugin>) -> Option<&'static str> {
        if self.deny_transports.iter().any(|name| name == transport) {
            return Some("deny-transports");
        }
        if excluded(self.allow_transports.as_deref(), |name| name == transport) {
            return Some("allow-transports");
        }
        let Some(plugin) = plugin else {
            return (self.require_plugin && transport != "unix").then_some("require-plugin");
        };
        if excluded(self.plugin_paths.as_deref(), |path| path == &plugin.path) {
            return Some("plugin-paths");
        }
        excluded(self.plugin_sha256.as_deref(), |pin| {
            plugin
                .sha256
                .as_ref()
                .is_some_and(|s| s.eq_ignore_ascii_case(pin))
        })
        .then_some("plugin-sha256")
    }

    fn hostname(&self, host: &str) -> Option<&'static str> {
        if self.deny_hosts.iter().any(|pattern| suffix(host, pattern)) {
            return Some("deny-hosts");
        }
        excluded(self.allow_hosts.as_deref(), |pattern| suffix(host, pattern))
            .then_some("allow-hosts")
    }

    fn relay(&self, addr: SocketAddr) -> Option<&'static str> {
        if self.deny_relays.contains(&addr) {
            return Some("deny-relays");
        }
        excluded(self.allow_relays.as_deref(), |a| *a == addr).then_some("allow-relays")
    }

    fn address(&self, ingress: bool, ip: Option<IpAddr>) -> Option<&'static str> {
        let (allow, deny, positive, negative) = if ingress {
            (
                &self.allow_ingress,
                &self.deny_ingress,
                "allow-ingress",
                "deny-ingress",
            )
        } else {
            (
                &self.allow_egress,
                &self.deny_egress,
                "allow-egress",
                "deny-egress",
            )
        };
        let matches = |range: &IpNet| ip.is_some_and(|addr| range.contains(&addr.to_canonical()));
        if deny.iter().any(|range| ip.is_none() || matches(range)) {
            return Some(negative);
        }
        excluded(allow.as_deref(), matches).then_some(positive)
    }
}

impl MachinePolicy {
    /// Check file sharing independently of remote access.
    ///
    /// # Errors
    /// A disabled share, untrusted source or minimum version locks access.
    pub fn share(&self) -> io::Result<()> {
        for source in self.sources() {
            let blocked = match &source.store {
                super::Store::Absent => false,
                super::Store::Untrusted { .. } => true,
                super::Store::Valid(file) => !file.allow_share || super::too_old(file).is_some(),
            };
            if blocked {
                let who = self.managed_by().unwrap_or("administrator");
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "machine policy managed by {who}: allow-share locked in {}",
                        source.path.display()
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Whether the terminal UI may look for a newer release in the
    /// background. An untrusted source or a newer `min-version` says no.
    #[must_use]
    pub fn allows_update_check(&self) -> bool {
        self.sources().all(|source| match &source.store {
            super::Store::Absent => true,
            super::Store::Untrusted { .. } => false,
            super::Store::Valid(file) => file.allow_update_check && super::too_old(file).is_none(),
        })
    }

    /// Check a transport whose peer address is chosen outside phux.
    ///
    /// # Errors
    /// Restrictions on an unobservable destination fail closed.
    pub fn opaque(&self, name: &str, ingress: bool) -> io::Result<()> {
        self.transport(name, None)?;
        if !ingress {
            self.enforce(|rules| {
                if !rules.deny_hosts.is_empty() {
                    return Some("deny-hosts");
                }
                rules.allow_hosts.as_ref().map(|_| "allow-hosts")
            })?;
        }
        self.address(ingress, None)
    }

    fn enforce(&self, rule: impl Fn(&NetworkRules) -> Option<&'static str>) -> io::Result<()> {
        for source in self.sources() {
            if let Some(key) = source.valid().and_then(|file| rule(&file.network)) {
                let who = self.managed_by().unwrap_or("administrator");
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "machine policy managed by {who}: network.{key} in {}",
                        source.path.display()
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Check the transport before opening a socket or starting a provider.
    ///
    /// # Errors
    /// Returns the locking policy key and source.
    pub fn transport(&self, name: &str, plugin: Option<&NetworkPlugin>) -> io::Result<()> {
        let feature = match name {
            "relay" => Feature::Relay,
            "forward" => Feature::Forwarding,
            "unix" => return self.enforce(|r| r.route(name, None)),
            _ => Feature::Remote,
        };
        if let Some(reason) = self.refusal(feature) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
        }
        if name == "relay" {
            self.enforce(|r| r.route("quic", None))?;
        }
        self.enforce(|r| r.route(name, plugin))
    }

    /// Check a destination before resolution, never a TLS name override.
    ///
    /// # Errors
    /// Returns the hostname restriction that refused the request.
    pub fn hostname(&self, host: &str) -> io::Result<()> {
        self.enforce(|r| r.hostname(host))
    }

    /// Check an exact relay destination, including the port.
    ///
    /// # Errors
    /// Returns the relay restriction that refused the request.
    pub fn relay(&self, addr: SocketAddr) -> io::Result<()> {
        self.transport("relay", None)?;
        self.enforce(|r| r.relay(addr))
    }

    /// Check a peer address. Unknown addresses fail closed under CIDR rules.
    ///
    /// # Errors
    /// Returns the CIDR restriction that refused the request.
    pub fn address(&self, ingress: bool, ip: Option<IpAddr>) -> io::Result<()> {
        if let Some(peer) = ip {
            self.overlay_address(peer)?;
        }
        self.enforce(|r| r.address(ingress, ip))
    }

    /// Apply overlay controls to known tailnet ranges, even for raw IPs.
    ///
    /// # Errors
    /// Returns the overlay transport restriction for a tailnet address.
    pub fn overlay_address(&self, ip: IpAddr) -> io::Result<()> {
        if phux_config_core::remote::is_tailnet(ip.to_canonical()) {
            self.transport("overlay", None)?;
        }
        Ok(())
    }
}

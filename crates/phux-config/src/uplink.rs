//! Satellite uplink registry schema (ADR-0182).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// How this server is linked to a hub (`phux host join`).
///
/// Only [`UplinkLink::Full`] is dialed. Mail-only and share-only entries
/// never dial `phux-satellite/1`, so the hub gains no terminal on this machine.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum UplinkLink {
    /// Dial the hub and serve its terminal streams.
    #[default]
    Full,
    /// Mail and claims only. The server does not dial the hub.
    MailOnly,
    /// The share channel only. The server does not dial the hub.
    ShareOnly,
}

impl UplinkLink {
    /// Whether this link is the full terminal uplink.
    #[must_use]
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// The config spelling: `full`, `mail-only`, or `share-only`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::MailOnly => "mail-only",
            Self::ShareOnly => "share-only",
        }
    }

    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if signature"
    )]
    const fn is_full_ref(link: &Self) -> bool {
        link.is_full()
    }
}

/// A hub this server dials out to and serves as a satellite, written by
/// `phux host join`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UplinkConfigEntry {
    /// The satellite name the hub enrolled this server as: its
    /// `ResourceId::Satellite.host` on the hub.
    pub name: String,

    /// The hub's QUIC listener as `HOST:PORT`.
    pub hub: String,

    /// The TLS server name offered to the hub, when it is not `hub`'s host.
    #[serde(
        default,
        rename = "server-name",
        skip_serializing_if = "Option::is_none"
    )]
    pub server_name: Option<String>,

    /// `sha256:` fingerprint of the hub's workload CA: the only trust the
    /// uplink extends to the hub's certificate.
    #[serde(rename = "ca-fingerprint")]
    pub ca_fingerprint: String,

    /// The enrolled satellite certificate chain (PEM, leaf then CA).
    #[serde(rename = "client-cert")]
    pub client_cert: PathBuf,

    /// Its private key: an owner-only file, never inline.
    #[serde(rename = "client-key")]
    pub client_key: PathBuf,

    /// Whether the server keeps this uplink up.
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// `full` dials the hub. `mail-only` and `share-only` do not, so the hub
    /// reaches no terminal here. Absent means `full`.
    #[serde(default, skip_serializing_if = "UplinkLink::is_full_ref")]
    pub link: UplinkLink,
}

impl UplinkConfigEntry {
    /// The hub's host and port from [`Self::hub`].
    pub fn hub_host_port(&self) -> Result<(String, u16), String> {
        split_host_port(&self.hub)
    }
}

/// Split a hub endpoint, `HOST:PORT` with IPv6 bracketed and no scheme, the
/// way a join code and an `[[uplink]]` entry read it.
///
/// # Errors
///
/// Wording naming the endpoint, for an empty host or a missing or zero port.
pub fn split_host_port(hub: &str) -> Result<(String, u16), String> {
    let malformed = || format!("{hub:?} is not HOST:PORT");
    let (host, port) = match hub.strip_prefix('[') {
        Some(rest) => rest.split_once("]:").ok_or_else(malformed)?,
        None => hub.rsplit_once(':').ok_or_else(malformed)?,
    };
    let port = port.parse::<u16>().ok().filter(|port| *port != 0);
    match port {
        Some(port) if !host.is_empty() && !host.contains(['/', '[', ']']) => {
            Ok((host.to_owned(), port))
        }
        _ => Err(malformed()),
    }
}

const fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uplink_entries_use_kebab_case_and_fail_closed() {
        let entry: UplinkConfigEntry = toml::from_str(
            "name = \"sandbox\"\nhub = \"hub.example:8788\"\nca-fingerprint = \"sha256:ab\"\n\
             client-cert = \"/s/u.pem\"\nclient-key = \"/s/u.key\"\n",
        )
        .expect("uplink entry parses");
        assert!(entry.enabled);
        assert!(entry.link.is_full());
        assert_eq!(entry.server_name, None);
        assert_eq!(entry.client_key, PathBuf::from("/s/u.key"));

        let mail: UplinkConfigEntry = toml::from_str(
            "name = \"sandbox\"\nhub = \"hub.example:8788\"\nca-fingerprint = \"sha256:ab\"\n\
             client-cert = \"/s/u.pem\"\nclient-key = \"/s/u.key\"\nlink = \"mail-only\"\n",
        )
        .expect("mail-only link parses");
        assert_eq!(mail.link, UplinkLink::MailOnly);
        let share: UplinkConfigEntry = toml::from_str(
            "name = \"sandbox\"\nhub = \"hub.example:8788\"\nca-fingerprint = \"sha256:ab\"\n\
             client-cert = \"/s/u.pem\"\nclient-key = \"/s/u.key\"\nlink = \"share-only\"\n",
        )
        .expect("share-only link parses");
        assert_eq!(share.link, UplinkLink::ShareOnly);

        let err = toml::from_str::<UplinkConfigEntry>(
            "name = \"s\"\nhub = \"h:1\"\nca-fingerprint = \"x\"\nclient-cert = \"/c\"\n\
             client-key = \"/k\"\nmail-only = true\n",
        )
        .expect_err("the old mail-only boolean is not a link");
        assert!(err.to_string().contains("mail-only"), "{err}");

        let err = toml::from_str::<UplinkConfigEntry>(
            "name = \"s\"\nhub = \"h:1\"\nca-fingerprint = \"x\"\nclient-cert = \"/c\"\n\
             client-key = \"/k\"\ntoken-file = \"/t\"\n",
        )
        .expect_err("unknown uplink keys fail closed");
        assert!(err.to_string().contains("token-file"), "{err}");
        assert!(
            toml::from_str::<UplinkConfigEntry>("name = \"s\"\nhub = \"h:1\"\n").is_err(),
            "the CA pin and identity are required"
        );
    }
}

//! Satellite uplink registry schema.

use std::path::PathBuf;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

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
///
/// `mail-only = true` is the v0.114 spelling. It still loads as
/// [`UplinkLink::MailOnly`]. Combining it with `link = "full"` is refused.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, schemars::JsonSchema)]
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

/// How `mail-only` (v0.114) and `link` combine.
///
/// `mail-only = true` with no `link`, or with `link = "mail-only"`, is
/// mail-only. `mail-only = true` with `link = "full"` is refused.
pub(crate) fn resolve_legacy_mail_only(
    mail_only: Option<bool>,
    link: Option<UplinkLink>,
) -> Result<UplinkLink, &'static str> {
    match (mail_only, link) {
        (Some(true), Some(UplinkLink::Full)) => {
            Err("mail-only = true cannot be combined with link = \"full\"")
        }
        (Some(true), Some(link)) if link != UplinkLink::MailOnly => {
            Err("mail-only = true cannot be combined with a different link")
        }
        (Some(true), _) => Ok(UplinkLink::MailOnly),
        (Some(false), Some(UplinkLink::MailOnly)) => {
            Err("mail-only = false cannot be combined with link = \"mail-only\"")
        }
        (_, Some(link)) => Ok(link),
        (None | Some(false), None) => Ok(UplinkLink::Full),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UplinkDe {
    name: String,
    hub: String,
    #[serde(default, rename = "server-name")]
    server_name: Option<String>,
    #[serde(rename = "ca-fingerprint")]
    ca_fingerprint: String,
    #[serde(rename = "client-cert")]
    client_cert: PathBuf,
    #[serde(rename = "client-key")]
    client_key: PathBuf,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    link: Option<UplinkLink>,
    #[serde(default, rename = "mail-only")]
    mail_only: Option<bool>,
}

impl<'de> Deserialize<'de> for UplinkConfigEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = UplinkDe::deserialize(deserializer)?;
        let link = resolve_legacy_mail_only(raw.mail_only, raw.link).map_err(D::Error::custom)?;
        Ok(Self {
            name: raw.name,
            hub: raw.hub,
            server_name: raw.server_name,
            ca_fingerprint: raw.ca_fingerprint,
            client_cert: raw.client_cert,
            client_key: raw.client_key,
            enabled: raw.enabled,
            link,
        })
    }
}

/// Split a hub endpoint, `HOST:PORT` with IPv6 bracketed and no scheme, the
/// way a join code and an `[[uplink]]` entry read it.
///
/// # Errors
///
/// Wording naming the endpoint, for an empty host or a missing or zero port.
pub fn split_host_port(hub: &str) -> Result<(String, u16), String> {
    let malformed = || format!("{} is not HOST:PORT", phux_protocol::text::quoted(hub));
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

        let legacy = toml::from_str::<UplinkConfigEntry>(
            "name = \"s\"\nhub = \"h:1\"\nca-fingerprint = \"x\"\nclient-cert = \"/c\"\n\
             client-key = \"/k\"\nmail-only = true\n",
        )
        .expect("v0.114 mail-only = true still loads");
        assert_eq!(legacy.link, UplinkLink::MailOnly);

        let conflict = toml::from_str::<UplinkConfigEntry>(
            "name = \"s\"\nhub = \"h:1\"\nca-fingerprint = \"x\"\nclient-cert = \"/c\"\n\
             client-key = \"/k\"\nmail-only = true\nlink = \"full\"\n",
        )
        .expect_err("mail-only = true with link = full is refused");
        assert!(conflict.to_string().contains("link"), "{conflict}");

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

    #[test]
    fn a_v0_114_config_and_chat_record_keep_mail_only() {
        let config = r#"
            [[uplink]]
            name = "sandbox"
            hub = "hub.example:8788"
            ca-fingerprint = "sha256:ab"
            client-cert = "/s/u.pem"
            client-key = "/s/u.key"
            mail-only = true
        "#;
        let loaded = crate::parse_str(config, std::path::Path::new("config.toml"))
            .expect("a v0.114 uplink config loads");
        assert_eq!(loaded.uplink[0].link, UplinkLink::MailOnly);

        let record = r#"{
            "name": "participant-a",
            "hub": "hub.example:8788",
            "ca-fingerprint": "sha256:abab",
            "client-cert": "/credentials/participant-a/cert.pem",
            "client-key": "/credentials/participant-a/key.pem",
            "mail-only": true
        }"#;
        let entry: UplinkConfigEntry =
            serde_json::from_str(record).expect("a v0.167 chat route entry loads");
        assert_eq!(entry.link, UplinkLink::MailOnly);
    }
}

//! Remote share access over [`SHARE_ALPN`].
//!
//! Both a share credential and a full-join satellite dial this ALPN. The hub
//! computes authority per request. Mail-only uplinks are not share links.
//!
//! [`SHARE_ALPN`]: phux_protocol::policy::SHARE_ALPN

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use phux_config::{UplinkConfigEntry, UplinkLink};
use phux_dial::{CertTrust, QuicDial, TlsClientIdentity};
use phux_protocol::policy::SHARE_ALPN;
use phux_protocol::share::{ShareGrammarError, SharePath};

/// A hub uplink this machine can use for shares.
#[derive(Debug, Clone)]
pub struct ShareLink {
    name: String,
    hub: String,
    host: String,
    port: u16,
    server_name: String,
    ca: String,
    client_cert: PathBuf,
    client_key: PathBuf,
    link: UplinkLink,
}

/// Enabled full and share-only uplinks. Mail-only is not a share link.
///
/// # Errors
///
/// An enabled entry that is not a usable share uplink.
pub fn share_links(entries: &[UplinkConfigEntry]) -> Result<Vec<ShareLink>, String> {
    entries
        .iter()
        .filter(|entry| {
            entry.enabled && matches!(entry.link, UplinkLink::Full | UplinkLink::ShareOnly)
        })
        .map(ShareLink::from_entry)
        .collect()
}

impl ShareLink {
    /// Build a link from one uplink entry.
    ///
    /// # Errors
    ///
    /// Mail-only, a relative identity, or a hub endpoint that is not `HOST:PORT`.
    pub fn from_entry(entry: &UplinkConfigEntry) -> Result<Self, String> {
        if !matches!(entry.link, UplinkLink::Full | UplinkLink::ShareOnly) {
            return Err(format!(
                "[[uplink]] {:?} is {}, not a share link",
                entry.name,
                entry.link.as_str()
            ));
        }
        if !entry.client_cert.is_absolute() || !entry.client_key.is_absolute() {
            return Err(format!(
                "[[uplink]] {:?} client-cert and client-key must be absolute paths",
                entry.name
            ));
        }
        let (host, port) = entry.hub_host_port()?;
        let ca = phux_config::known_authorities::canonical_authority(&entry.ca_fingerprint)
            .ok_or_else(|| format!("[[uplink]] {:?} ca-fingerprint is not sha256:", entry.name))?;
        Ok(Self {
            name: entry.name.clone(),
            hub: entry.hub.clone(),
            server_name: entry.server_name.clone().unwrap_or_else(|| host.clone()),
            host,
            port,
            ca,
            client_cert: entry.client_cert.clone(),
            client_key: entry.client_key.clone(),
            link: entry.link,
        })
    }

    /// Whether this uplink is share-only (a share credential) or a full join.
    #[must_use]
    pub const fn link(&self) -> UplinkLink {
        self.link
    }

    /// The satellite or share name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Dial `phux-share/1`. Both key kinds use this ALPN.
    ///
    /// # Errors
    ///
    /// The hub could not be resolved or the handshake failed.
    pub async fn connect(&self) -> Result<(quinn::Endpoint, quinn::Connection), String> {
        let addr = match self.host.parse::<IpAddr>() {
            Ok(ip) => SocketAddr::new(ip, self.port),
            Err(_) => tokio::net::lookup_host((self.host.as_str(), self.port))
                .await
                .map_err(|err| format!("resolve {}: {err}", self.hub))?
                .next()
                .ok_or_else(|| format!("resolve {}: no addresses", self.hub))?,
        };
        let plan = QuicDial {
            addr,
            server_name: self.server_name.clone(),
            token: None,
            trust: CertTrust::Authority {
                ca: self.ca.clone(),
            },
            identity: Some(TlsClientIdentity::PemFiles {
                certificate: self.client_cert.clone(),
                private_key: self.client_key.clone(),
            }),
            inner: None,
        };
        phux_dial::quic::connect_with_alpn(&plan, SHARE_ALPN)
            .await
            .map_err(|err| err.to_string())
    }
}

/// Names a hub returned for `pull`. One escape or absolute name refuses the listing.
///
/// # Errors
///
/// [`ShareGrammarError`] when any name is not a canonical relative path.
pub fn accept_pull_listing<S: AsRef<str>>(
    names: &[S],
) -> Result<Vec<SharePath>, ShareGrammarError> {
    names
        .iter()
        .map(|name| checked_pull_name(name.as_ref()))
        .collect()
}

/// A name the hub returned for `pull`, checked before it is joined onto DEST.
///
/// `../x` and an absolute name are refused. Comparison later uses
/// [`ShareScope::covers`](phux_protocol::share::ShareScope::covers) on this path.
///
/// # Errors
///
/// [`ShareGrammarError`] when the name is not a canonical relative path.
pub fn checked_pull_name(name: &str) -> Result<SharePath, ShareGrammarError> {
    SharePath::parse(name)
}

/// The sibling written when a push sees a stale revision.
#[must_use]
pub fn conflict_copy_name(name: &str, timestamp: &str, host: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.contains('/') => {
            format!("{stem} (conflict {timestamp} {host}).{ext}")
        }
        _ => format!("{name} (conflict {timestamp} {host})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_refuses_escape_and_absolute_names() {
        assert!(checked_pull_name("../x").is_err());
        assert!(checked_pull_name("/tmp/x").is_err());
        assert!(checked_pull_name("docs/a").is_ok());
    }

    #[test]
    fn a_malicious_hub_listing_is_refused() {
        assert!(accept_pull_listing(&["docs/a", "../x"]).is_err());
        assert!(accept_pull_listing(&["/tmp/x"]).is_err());
        let kept = accept_pull_listing(&["docs/a"]).expect("a relative name");
        assert_eq!(kept[0].as_str(), "docs/a");
    }

    #[test]
    fn a_stale_push_names_a_sibling_conflict_copy() {
        assert_eq!(
            conflict_copy_name("notes.txt", "2026-11-30T10:00:00Z", "box"),
            "notes (conflict 2026-11-30T10:00:00Z box).txt"
        );
    }

    #[test]
    fn mail_only_is_not_a_share_link() {
        let entry = UplinkConfigEntry {
            name: "box".to_owned(),
            hub: "hub.example:8788".to_owned(),
            server_name: None,
            ca_fingerprint: format!("sha256:{}", "ab".repeat(32)),
            client_cert: PathBuf::from("/c.pem"),
            client_key: PathBuf::from("/c.key"),
            enabled: true,
            link: UplinkLink::MailOnly,
        };
        assert!(ShareLink::from_entry(&entry).is_err());
        let mut full = entry;
        full.link = UplinkLink::Full;
        assert!(
            share_links(std::slice::from_ref(&full)).unwrap()[0]
                .link()
                .is_full()
        );
    }
}

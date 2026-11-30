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

    /// The ALPN a share key is offered on. Never the terminal ALPN.
    #[must_use]
    pub const fn alpn() -> &'static [u8] {
        SHARE_ALPN
    }

    /// The dial a share key uses: this uplink's certificate, no bearer token.
    ///
    /// `token: None` sends no owner preamble. `identity: Some` presents the
    /// enrolled certificate and does not read `PHUX_WORKLOAD_CERT`.
    fn dial_plan(&self, addr: SocketAddr) -> QuicDial {
        QuicDial {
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
        }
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
        phux_dial::quic::connect_with_alpn(&self.dial_plan(addr), Self::alpn())
            .await
            .map_err(|err| err.to_string())
    }

    /// One share request on `phux-share/1`, using this uplink's certificate.
    ///
    /// # Errors
    ///
    /// The hub could not be reached, or its reply is not UTF-8.
    pub fn exchange(&self, line: &str) -> Result<String, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| format!("could not start a runtime: {err}"))?;
        runtime.block_on(self.call(line))
    }

    async fn call(&self, line: &str) -> Result<String, String> {
        let (endpoint, connection) = self.connect().await?;
        let reply = async {
            let (mut send, mut recv) = connection
                .open_bi()
                .await
                .map_err(|err| format!("open share stream: {err}"))?;
            let mut bytes = line.as_bytes().to_vec();
            if !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
            send.write_all(&bytes)
                .await
                .map_err(|err| format!("send share request: {err}"))?;
            send.finish()
                .map_err(|err| format!("finish share request: {err}"))?;
            let reply = recv
                .read_to_end(1 << 20)
                .await
                .map_err(|err| format!("read share reply: {err}"))?;
            String::from_utf8(reply).map_err(|_| "the hub reply is not UTF-8".to_owned())
        }
        .await;
        connection.close(0_u32.into(), b"done");
        drop(endpoint);
        reply
    }
}

/// Send `line` on the one enabled share uplink.
///
/// A share key is that uplink's certificate on [`SHARE_ALPN`]. There is no
/// owner-socket fallback.
///
/// # Errors
///
/// No share uplink, more than one, or the hub call failed.
///
/// [`SHARE_ALPN`]: phux_protocol::policy::SHARE_ALPN
pub fn exchange_configured(line: &str) -> Result<String, String> {
    let config = phux_config::loader::load().map_err(|err| format!("load hub config: {err}"))?;
    let mut found = share_links(&config.uplink)?;
    let chosen = match found.len() {
        0 => {
            return Err(
                "no share uplink; a share key is sent only on phux-share/1, never on the owner socket"
                    .to_owned(),
            );
        }
        1 => found.remove(0),
        _ => return Err("multiple share uplinks; name is ambiguous".to_owned()),
    };
    chosen.exchange(line)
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

    #[test]
    fn a_share_key_is_its_certificate_on_share_alpn() {
        let entry = UplinkConfigEntry {
            name: "box".to_owned(),
            hub: "127.0.0.1:8788".to_owned(),
            server_name: None,
            ca_fingerprint: format!("sha256:{}", "ab".repeat(32)),
            client_cert: PathBuf::from("/share.pem"),
            client_key: PathBuf::from("/share.key"),
            enabled: true,
            link: UplinkLink::ShareOnly,
        };
        let link = ShareLink::from_entry(&entry).expect("share-only uplink");
        assert_eq!(ShareLink::alpn(), SHARE_ALPN);
        assert_ne!(ShareLink::alpn(), phux_protocol::policy::QUIC_ALPN);
        let plan = link.dial_plan("127.0.0.1:8788".parse().expect("addr"));
        assert!(plan.token.is_none(), "a share key sends no owner bearer");
        match plan.identity {
            Some(TlsClientIdentity::PemFiles {
                certificate,
                private_key,
            }) => {
                assert_eq!(certificate, PathBuf::from("/share.pem"));
                assert_eq!(private_key, PathBuf::from("/share.key"));
            }
            Some(_) => panic!("a share key is the uplink certificate, not an env workload cert"),
            None => panic!("a share key must present its certificate"),
        }
    }
}

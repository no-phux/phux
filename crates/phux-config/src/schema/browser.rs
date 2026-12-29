//! `[browser]`: the certificate that browsers get (`docs/remote-reference.md#a-certificate-that-browsers-trust`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// `[browser]`: a certificate that browsers trust, beside the server's own one.
/// Read once at start; what it names is read again when it changes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct BrowserCfg {
    /// `tailscale`, for the one that Tailscale gets for this machine's name,
    /// or the path of a PEM file with the chain. Unset, browsers get the
    /// server's own, which they refuse.
    pub certificate: Option<String>,
    /// The path of the PEM private key, when `certificate` is a path.
    pub key: Option<String>,
}

/// Where the certificate for browsers comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserCertificate {
    /// The local Tailscale client gets and renews it.
    Tailscale,
    /// Somebody else writes these two files.
    Files {
        /// The chain, leaf first.
        cert: PathBuf,
        /// Its private key.
        key: PathBuf,
    },
}

impl BrowserCfg {
    /// Where to get the certificate, when one is wanted.
    ///
    /// # Errors
    ///
    /// The two keys don't fit together.
    pub fn source(&self) -> Result<Option<BrowserCertificate>, String> {
        match (self.certificate.as_deref(), self.key.as_deref()) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err("`key` needs a `certificate` beside it".to_owned()),
            (Some("tailscale"), None) => Ok(Some(BrowserCertificate::Tailscale)),
            (Some("tailscale"), Some(_)) => {
                Err("Tailscale keeps the key of its certificate: leave out `key`".to_owned())
            }
            (Some(_), None) => Err(
                "`certificate` is \"tailscale\", or a path with the path of its `key` beside it"
                    .to_owned(),
            ),
            (Some(cert), Some(key)) => {
                let [cert, key] = [cert, key].map(crate::theme::expand_home);
                if cert.is_absolute() && key.is_absolute() {
                    Ok(Some(BrowserCertificate::Files { cert, key }))
                } else {
                    Err("`certificate` and `key` have to be whole paths".to_owned())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BrowserCertificate, BrowserCfg};

    fn source(text: &str) -> Result<Option<BrowserCertificate>, String> {
        let parsed: BrowserCfg = toml::from_str(text).map_err(|why| why.to_string())?;
        parsed.source()
    }

    #[test]
    fn it_is_tailscales_or_two_files_and_nothing_by_itself() {
        assert_eq!(source(""), Ok(None));
        let tailscale = source("certificate = \"tailscale\"");
        assert_eq!(tailscale, Ok(Some(BrowserCertificate::Tailscale)));
        let files = source("certificate = \"/etc/box.pem\"\nkey = \"/etc/box.key\"");
        let (cert, key) = ("/etc/box.pem".into(), "/etc/box.key".into());
        assert_eq!(files, Ok(Some(BrowserCertificate::Files { cert, key })));
        for wrong in [
            "key = \"/etc/box.key\"",
            "certificate = \"/etc/box.pem\"",
            "certificate = \"box.pem\"\nkey = \"box.key\"",
            "certificate = \"tailscale\"\nkey = \"/etc/box.key\"",
            "cert = \"/etc/box.pem\"",
        ] {
            assert!(source(wrong).is_err(), "{wrong}");
        }
    }
}

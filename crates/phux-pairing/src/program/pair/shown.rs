//! What `phux pair` only looks at, and the certificate it may have to make.

use std::path::{Path, PathBuf};

use phux_config::BrowserCfg;
use phux_edge::auth::TokenStore;
use phux_edge::transport::tls;
use serde_json::{Value, json};

use super::{Desk, Said};
use crate::commands::pair::CertificateState as State;
use crate::commands::pair::{
    Opens, browser_pin, certificate_state, opens_in_a_browser, resolve_certificate_paths,
};

/// Nothing is made where the store can't be read.
pub(super) fn store(tokens: &Path) -> Said {
    TokenStore::load(tokens)?;
    Ok(json!({}))
}

/// Where this computer is in a private network, and with `names` what it is
/// called there.
pub(super) fn addresses(names: bool) -> Value {
    let magic_dns = names
        .then(phux_config::overlay::detect_magic_dns)
        .flatten()
        .map(|found| json!({ "name": found.name, "addresses": found.addresses }));
    json!({ "overlay": phux_config::overlay::detect(), "magic_dns": magic_dns })
}

/// Whether a browser would open `url`, and how it stands with the certificate
/// of `[browser]`.
pub(super) fn opens(url: &str) -> Value {
    let config = phux_config::loader::load_from(&phux_config::loader::config_path());
    let browser = config.map_or_else(|_| BrowserCfg::default(), |config| config.browser);
    let (word, why) = match opens_in_a_browser(url, browser_pin(&browser)) {
        Opens::Yes => ("yes", None),
        Opens::Untrusted => ("untrusted", None),
        Opens::UnknownIssuer => ("unknown_issuer", None),
        Opens::WhereKnown => ("where_known", None),
        Opens::AsksForOne => ("asks_for_one", None),
        Opens::Unknown(why) => ("unknown", Some(why)),
    };
    let (state, name, trouble) = match certificate_state(&browser) {
        State::Off => ("off", None, None),
        State::Trouble(why) => ("trouble", None, Some(why)),
        State::Ready(name) => ("ready", name, None),
    };
    json!({
        "opens": word,
        "why": why,
        "certificate": state,
        "name": name,
        "certificate_why": trouble,
    })
}

impl Desk {
    /// What the server shows, made first if it has none yet. One that somebody
    /// named is never written over.
    pub(super) fn certificate(
        &self,
        cert: Option<PathBuf>,
        make_for: Option<&[String]>,
        covers: &[String],
    ) -> Value {
        let at = resolve_certificate_paths(cert);
        let mut warnings = Vec::new();
        if let Some(names) = make_for.filter(|_| !at.operator_supplied)
            && let Err(why) = tls::ensure_server_identity(&at.cert, &at.key, names, &self.paths)
        {
            warnings.push(format!("could not provision certificate: {why}"));
        }
        let fingerprint = tls::cert_fingerprint(&at.cert)
            .map_err(|why| warnings.push(format!("could not read certificate fingerprint: {why}")));
        json!({
            "cert": at.cert,
            "key": at.key,
            "exists": at.cert.exists(),
            "fingerprint": fingerprint.ok(),
            "authority": tls::presented_authority(&at.cert).ok().flatten(),
            "uncovered": tls::uncovered_names(&at.cert, covers).unwrap_or_default(),
            "warnings": warnings,
        })
    }
}

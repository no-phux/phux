//! How it stands with the certificate of `[browser]`, asked as the server asks
//! for it. Tailscale gets one now if it has none: the settings say that it may.

use phux_config::{BrowserCertificate, BrowserCfg};
use phux_dial::cert;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// Nobody asked for one.
    Off,
    Trouble(String),
    /// It is there, and for this name if that is known.
    Ready(Option<String>),
}

pub(crate) fn state(browser: &BrowserCfg) -> State {
    let source = match browser.source() {
        Ok(Some(source)) => source,
        Ok(None) => return State::Off,
        Err(why) => return State::Trouble(why),
    };
    let found = match source {
        BrowserCertificate::Tailscale => {
            phux_config::tailnet::certificate(&|| false).map(|made| Some(made.name))
        }
        BrowserCertificate::Files { cert, key } => cert::load_certs(&cert)
            .map_err(|why| format!("{}: {why}", cert.display()))
            .and_then(|_| {
                let key_is = cert::load_key(&key);
                key_is.map_err(|why| format!("{}: {why}", key.display()))
            })
            .map(|_| None),
    };
    found.map_or_else(State::Trouble, State::Ready)
}

/// The fingerprint of the certificate, when somebody else writes its file.
pub(super) fn pin(browser: &BrowserCfg) -> Option<String> {
    match browser.source() {
        Ok(Some(BrowserCertificate::Files { cert, .. })) => cert::cert_fingerprint(&cert).ok(),
        _ => None,
    }
}

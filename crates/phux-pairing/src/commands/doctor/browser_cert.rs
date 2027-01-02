//! The certificate that browsers get, when `[browser]` asks for one.

use super::Check;
use crate::commands::pair::{CertificateState, certificate_state};

#[must_use]
pub fn check_browser_cert() -> Option<Check> {
    // A file that does not load has a check of its own.
    let path = phux_config::loader::config_path();
    let config = phux_config::loader::load_from(&path).ok()?;
    browser_cert_check(certificate_state(&config.browser))
}

fn browser_cert_check(state: CertificateState) -> Option<Check> {
    let name = "browser-cert";
    match state {
        CertificateState::Off => None,
        CertificateState::Trouble(why) => Some(Check::warn(
            name,
            why,
            "until then browsers can't open links to this computer; paired devices are not \
             concerned",
        )),
        CertificateState::Ready(whose) => {
            let whose = whose.map_or_default(|whose| format!(" for {whose}"));
            Some(Check::pass(
                name,
                format!("browsers get a certificate{whose}"),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CertificateState, browser_cert_check};

    #[test]
    fn it_speaks_only_when_one_is_asked_for() {
        assert!(browser_cert_check(CertificateState::Off).is_none());
        let trouble = browser_cert_check(CertificateState::Trouble("no key".to_owned()));
        assert!(trouble.is_some_and(|check| check.detail.contains("no key")));
        let ready = browser_cert_check(CertificateState::Ready(Some("box.test".to_owned())));
        assert!(ready.is_some_and(|check| check.detail.contains("box.test")));
    }
}

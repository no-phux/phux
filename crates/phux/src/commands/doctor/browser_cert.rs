//! Whether browsers opening a live share link will trust the server's
//! certificate (`docs/remote-reference.md#a-certificate-browsers-trust`).

use std::path::PathBuf;

use super::Check;

pub(super) fn check_browser_cert() -> Option<Check> {
    let tokens = std::env::var_os("PHUX_WS_TOKENS")
        .map_or_else(phux_server::auth::default_token_store_path, PathBuf::from);
    let now = jiff::Timestamp::now();
    let live = phux_server::auth::list_credentials(&tokens)
        .ok()?
        .iter()
        .filter(|credential| {
            credential.principal == phux_server::auth::SHARE_LINK_PRINCIPAL
                && !credential.revoked
                && credential.expires_at.is_some_and(|at| at > now)
        })
        .count();
    browser_cert_check(live, crate::commands::share::browser_cert_problem())
}

/// Silent with no live share link: only browsers care, and only share links
/// send people to one.
fn browser_cert_check(live_links: usize, problem: Option<String>) -> Option<Check> {
    if live_links == 0 {
        return None;
    }
    Some(problem.map_or_else(
        || {
            Check::pass(
                "browser-cert",
                format!("{live_links} live share link(s); browsers trust the server certificate"),
            )
        },
        |problem| {
            Check::warn(
                "browser-cert",
                format!("{live_links} live share link(s), but {problem}"),
                "`tailscale cert NAME.ts.net` and set PHUX_WS_TLS_CERT/PHUX_WS_TLS_KEY to it, \
                 which re-pairs every device (docs/remote-reference.md#a-certificate-browsers-trust); \
                 or accept the browser's warning",
            )
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::browser_cert_check;
    use crate::commands::doctor::Status;

    #[test]
    fn warns_only_when_a_live_share_link_meets_an_untrusted_certificate() {
        assert!(browser_cert_check(0, Some("self-signed".to_owned())).is_none());
        let warned = browser_cert_check(1, Some("self-signed".to_owned()));
        assert!(warned.is_some_and(|check| {
            check.status == Status::Warn
                && check.detail.contains("self-signed")
                && check
                    .hint
                    .is_some_and(|hint| hint.contains("tailscale cert"))
        }));
        let fine = browser_cert_check(2, None);
        assert!(fine.is_some_and(|check| check.status == Status::Pass));
    }
}

//! Join flags are decided before a single-use ticket is redeemed.

use phux_config::UplinkLink;

/// The link `phux host join` will record, or why the flag cannot redeem this
/// code.
pub(super) const fn requested_link(
    code_link: UplinkLink,
    mail_only: bool,
) -> Result<UplinkLink, &'static str> {
    match (code_link, mail_only) {
        (UplinkLink::Full, true) | (UplinkLink::MailOnly, _) => Ok(UplinkLink::MailOnly),
        (link, false) => Ok(link),
        (_, true) => Err("this code is a different kind of join"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn legacy_table() -> toml_edit::DocumentMut {
        r#"
            [[uplink]]
            name = "sandbox"
            hub = "hub.example:8788"
            ca-fingerprint = "sha256:ab"
            client-cert = "/s/u.pem"
            client-key = "/s/u.key"
            mail-only = true
        "#
        .parse()
        .unwrap()
    }

    /// The legacy table re-joined with `link`.
    fn refill(link: UplinkLink) -> toml_edit::DocumentMut {
        let mut doc = legacy_table();
        let table = doc["uplink"][0].as_table_mut().unwrap();
        super::super::fill_uplink(
            table,
            &phux_config::UplinkConfigEntry {
                name: "sandbox".to_owned(),
                hub: "hub.example:8788".to_owned(),
                server_name: None,
                ca_fingerprint: "sha256:ab".to_owned(),
                client_cert: PathBuf::from("/s/u.pem"),
                client_key: PathBuf::from("/s/u.key"),
                enabled: true,
                link,
            },
        );
        doc
    }

    fn rejoin(link: UplinkLink) -> phux_config::UplinkLink {
        let text = refill(link).to_string();
        assert!(
            !text.contains("mail-only"),
            "the legacy key must not survive a re-join: {text}"
        );
        let loaded = phux_config::parse_str(&text, std::path::Path::new("config.toml"))
            .expect("the re-joined table loads");
        loaded.uplink[0].link
    }

    #[test]
    fn rejoining_a_v0_114_uplink_with_share_only_or_full_loads() {
        assert_eq!(rejoin(UplinkLink::ShareOnly), UplinkLink::ShareOnly);
        assert_eq!(rejoin(UplinkLink::Full), UplinkLink::Full);
    }

    #[test]
    fn a_mail_only_rejoin_writes_the_old_key_and_both_forms_load() {
        let doc = refill(UplinkLink::MailOnly);
        let table = doc["uplink"][0].as_table().unwrap();
        assert!(
            table.get("mail-only").is_some(),
            "this release writes the v0.114 key"
        );
        assert!(
            table.get("link").is_none(),
            "the new link key would break a rollback"
        );
        let text = doc.to_string();
        let loaded = phux_config::parse_str(&text, std::path::Path::new("config.toml")).unwrap();
        assert_eq!(loaded.uplink[0].link, UplinkLink::MailOnly);
        let modern = text.replace("mail-only = true", "link = \"mail-only\"");
        let loaded = phux_config::parse_str(&modern, std::path::Path::new("config.toml")).unwrap();
        assert_eq!(loaded.uplink[0].link, UplinkLink::MailOnly);
    }

    #[test]
    fn run_join_refuses_share_only_before_a_full_code_is_redeemed() {
        let code = phux_server::uplink::JoinCode {
            hub: "127.0.0.1:1".to_owned(),
            server_name: None,
            ca: format!("sha256:{}", "ab".repeat(32)),
            name: "box".to_owned(),
            ticket: "cd".repeat(32),
            link: UplinkLink::Full,
        };
        // Nobody is at that address: a join that was tried ends with 1.
        let exit = super::super::run_join(&code.to_link(), false, true, true);
        assert_eq!(exit, std::process::ExitCode::from(2));
        let of_a_share = phux_server::uplink::JoinCode {
            link: UplinkLink::ShareOnly,
            ..code
        };
        let exit = super::super::run_join(&of_a_share.to_link(), false, false, true);
        assert_eq!(exit, std::process::ExitCode::from(2));
    }
}

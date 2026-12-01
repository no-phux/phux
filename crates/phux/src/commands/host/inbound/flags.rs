//! Join flags are decided before a single-use ticket is redeemed.

use phux_config::UplinkLink;

/// The link `phux host join` will record, or why the flags cannot redeem
/// this code. A `--share-only` join of a full code is refused here, so the
/// hub never enrolls a satellite credential.
pub(super) fn requested_link(
    code_link: UplinkLink,
    mail_only: bool,
    share_only: bool,
) -> Result<UplinkLink, &'static str> {
    let requested = match (mail_only, share_only) {
        (true, true) => return Err("--mail-only and --share-only are different joins"),
        (true, false) => UplinkLink::MailOnly,
        (false, true) => UplinkLink::ShareOnly,
        (false, false) => code_link,
    };
    if share_only && code_link == UplinkLink::Full {
        return Err("a full join code cannot be redeemed with --share-only");
    }
    if code_link != UplinkLink::Full && code_link != requested {
        return Err("this code is a different kind of join");
    }
    Ok(requested)
}

/// Validate, then redeem. The redeem closure is not called when the flags
/// are refused.
#[cfg(test)]
fn check_then_redeem<T>(
    code_link: UplinkLink,
    mail_only: bool,
    share_only: bool,
    redeem: impl FnOnce(UplinkLink) -> T,
) -> Result<T, &'static str> {
    let requested = requested_link(code_link, mail_only, share_only)?;
    Ok(redeem(requested))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn share_only_does_not_redeem_a_full_code() {
        let mut redeemed = false;
        let result = check_then_redeem(UplinkLink::Full, false, true, |_| {
            redeemed = true;
        });
        assert!(result.is_err());
        assert!(!redeemed, "the single-use ticket stays unspent");
        assert_eq!(
            requested_link(UplinkLink::ShareOnly, false, true).unwrap(),
            UplinkLink::ShareOnly
        );
    }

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

    fn rejoin(link: UplinkLink) -> phux_config::UplinkLink {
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
        let text = doc.to_string();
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
                link: UplinkLink::MailOnly,
            },
        );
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
        let exit = super::super::run_join(&code.to_link(), false, true, true);
        assert_eq!(exit, std::process::ExitCode::from(2));
    }
}

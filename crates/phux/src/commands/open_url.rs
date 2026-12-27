//! `phux open-url`: ask the person typing in this pane to open a link on
//! their own machine (`docs/ssh.md#opening-links`).

/// How a person opens it themselves.
pub(super) fn by_hand(url: &str, host: &str) -> String {
    use phux_client::local_forward::LoopbackLink;
    let port = LoopbackLink::parse(url)
        .or_else(|| LoopbackLink::callback_in(url))
        .map(|link| link.port());
    let open = format!("open it yourself: {url}");
    match port {
        Some(port) => format!(
            "{open}\nto reach port {port} on {host} from your machine, run \
             `phux forward -L {port} --remote {host}` there first"
        ),
        None => open,
    }
}

#[cfg(test)]
mod tests {
    use super::no_opener;

    #[test]
    fn no_opener_hands_over_the_link_and_the_forward_for_a_local_port() {
        let local = no_opener("http://localhost:18765/callback", "fr-host");
        assert_eq!(
            local.err.message,
            "this terminal can't open links on fr-host"
        );
        assert!(
            local
                .err
                .remedy
                .starts_with("open it yourself: http://localhost:18765/callback\n"),
            "{}",
            local.err.remedy
        );
        assert!(
            local
                .err
                .remedy
                .contains("`phux forward -L 18765 --remote fr-host`"),
            "{}",
            local.err.remedy
        );
        let signin = no_opener(
            "https://auth.example/login?redirect_uri=http%3A%2F%2Flocalhost%3A9000%2Fcb",
            "fr-host",
        );
        assert!(
            signin.err.remedy.contains("-L 9000 "),
            "{}",
            signin.err.remedy
        );
        let web = no_opener("https://phux.sh", "fr-host");
        assert_eq!(web.err.remedy, "open it yourself: https://phux.sh");
    }
}

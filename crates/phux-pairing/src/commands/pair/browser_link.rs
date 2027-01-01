//! Links that open in a browser, and what keeps one from that.

use std::net::SocketAddr;

use phux_config::BrowserCfg;

use super::Advertised;
use super::certificate::{self, State};
use super::opens::{Opens, opens};
use crate::output::Severity;

/// The page that shows what a link gives. `https://phux.sh/connect` is another
/// one, for pairing a device, and the phone app takes its links.
const PAGE: &str = "https://link.phux.computer/";

/// A public certificate without the rest of its chain looks like a company's.
const WHOLE_CHAIN: &str = "if a public authority issued it, its file lacks the rest of the chain";

/// Say what keeps a browser from opening a link to there, and what helps. `again`
/// says how to make it with another address.
pub fn says_how_it_opens(at: &Advertised, is_own: bool, again: impl Fn(&str) -> String) {
    for (severity, line) in how_it_opens(at, is_own, again) {
        crate::output::diagnostic(severity, format_args!("{line}"));
    }
}

/// The lines of [`says_how_it_opens`], for who shows them another way.
pub(crate) fn how_it_opens(
    at: &Advertised,
    is_own: bool,
    again: impl Fn(&str) -> String,
) -> Vec<(Severity, String)> {
    let bound = at.bound;
    let config = phux_config::loader::load_from(&phux_config::loader::config_path());
    let browser = config.map_or_default(|config| config.browser);
    let opens = opens(&at.url, certificate::pin(&browser));
    let mut lines = Vec::new();
    if let Some(why) = opens.why_not() {
        lines.push((Severity::Warn, why));
        let helps = match opens {
            Opens::WhereKnown => vec![WHOLE_CHAIN.to_owned()],
            _ => helps(&browser, at, is_own, &again),
        };
        lines.extend(helps.into_iter().map(|help| (Severity::Info, help)));
    }
    if !is_own && bound.ip().is_loopback() {
        let why = format!(
            "phux listens on {bound} alone, where it may let in whoever comes, without a link: \
             let nothing pass others on to it, but have phux listen on another address"
        );
        lines.push((Severity::Warn, why));
    }
    let asks = "their browser may ask whether link.phux.computer may reach devices on their \
                network: without a yes it does not get here";
    lines.push((Severity::Info, asks.to_owned()));
    lines
}

/// What to do for a link that opens. Who named another address has something of
/// their own there.
fn helps(
    browser: &BrowserCfg,
    at: &Advertised,
    is_own: bool,
    again: &impl Fn(&str) -> String,
) -> Vec<String> {
    match certificate::state(browser) {
        State::Off if is_own => vec![
            "have Tailscale get a certificate that they trust: put `certificate = \"tailscale\"` \
             under `[browser]` in config.toml, then run `phux upgrade`. That writes the names of \
             this computer and its tailnet into public logs for good"
                .to_owned(),
            in_front(&at.url, at.bound, again),
        ],
        State::Off => Vec::new(),
        State::Trouble(why) => vec![format!("the certificate of `[browser]`: {why}")],
        State::Ready(Some(name)) if !at.url.contains(&format!("//{name}:")) => {
            let host = format!("{name}:{}", at.bound.port());
            vec![format!("the certificate is for {name}: {}", again(&host))]
        }
        State::Ready(_) => vec![
            "the server may not have the certificate of `[browser]` yet: `phux upgrade` has it \
             read the settings, and panes are kept"
                .to_owned(),
        ],
    }
}

/// The secret goes behind the `#`, which a browser sends to nobody. `kind` says
/// to the page what it is.
#[must_use]
pub fn link_to(url: &str, kind: &str, secret: &str) -> String {
    format!("{PAGE}?url={url}#{kind}={secret}")
}

/// How to get a link that opens: with something in front that has a
/// certificate. A listener for this computer alone asks nobody who they are, so
/// this is for others.
fn in_front(url: &str, bound: SocketAddr, again: impl Fn(&str) -> String) -> String {
    let port = bound.port();
    let at = if bound.ip().is_unspecified() {
        format!("localhost:{port}")
    } else {
        bound.to_string()
    };
    let host = url.trim_start_matches("wss://").rsplit_once(':');
    let host = host.map(|(host, _)| host);
    let host = host.filter(|host| host.ends_with(".ts.net"));
    let host = host.unwrap_or("COMPUTER.TAILNET.ts.net");
    format!(
        "or have something in front that has one. With Tailscale, run `tailscale serve --bg --https=443 https+insecure://{at}`, then {}; \
         whoever is on your tailnet can open that",
        again(&format!("{host}:443"))
    )
}

#[cfg(test)]
mod tests {
    use phux_client_runtime::pairing::{is_connect_link, redact_uri};

    use super::{in_front, link_to};

    #[test]
    fn a_link_leads_to_the_page_that_shows_and_not_to_the_one_that_pairs() {
        let link = link_to("wss://box.test:7443", "token", "5ec2e7");
        let page = "https://link.phux.computer/?url=wss://box.test:7443#token=5ec2e7";
        assert_eq!(link, page);
        assert!(!is_connect_link(&link));
        assert!(!redact_uri(&link).contains("5ec2e7"));
    }

    #[test]
    fn it_says_what_to_run_for_a_link_that_opens() -> Result<(), std::net::AddrParseError> {
        let again = |host: &str| format!("run `phux share link notes --host {host}`");
        let any = "0.0.0.0:7443".parse()?;
        let said = in_front("wss://box.tail12.ts.net:7443", any, again);
        assert!(said.contains("https+insecure://localhost:7443`"), "{said}");
        assert!(said.contains("notes --host box.tail12.ts.net:443`"));
        // An address is no name that a certificate is for.
        let one = "100.64.0.7:7443".parse()?;
        let said = in_front("wss://100.64.0.7:7443", one, again);
        assert!(said.contains("https+insecure://100.64.0.7:7443`"));
        assert!(said.contains("--host COMPUTER.TAILNET.ts.net:443`"));
        Ok(())
    }
}

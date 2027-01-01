//! `phux share link`: a link that shows one block or one session in a browser
//! (`docs/security.md#share-links`).

use std::net::SocketAddr;
use std::process::ExitCode;

use jiff::{SignedDuration, Timestamp};
use phux_config::BrowserCfg;
use phux_config::machine_policy::Feature;
use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::v2 as wire;
use phux_server::auth::{LinkTo, mint_share_link};
use serde_json::json;

use super::super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use super::certificate::{self, State};
use super::opens::{Opens, opens};
use crate::commands::duration::{DAY_MS, DurationArg, Secs};
use crate::commands::pair::{Advertised, PairHost, advertised_wss_url};

/// The page that shows what a link gives. `https://phux.sh/connect` is another
/// one, for pairing a device, and the phone app takes its links.
const PAGE: &str = "https://link.phux.computer/";

fn refused(why: impl Into<String>, remedy: &str) -> Refusal {
    Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE)
}

pub(super) async fn link(
    mut server: Server,
    name: &str,
    lasts: DurationArg<Secs, 1_000, DAY_MS>,
    host: Option<PairHost>,
) -> Done {
    if let Some(no) = crate::commands::policy::locked(Feature::Pairing) {
        return Err(Refusal::from_error(no, EXIT_FAILURE));
    }
    let (to, warning) = server.shown_by(name).await?;
    if let Some(warning) = warning {
        warn!("{warning}");
    }
    let socket = server.socket.clone();
    let is_own = host.is_none();
    let url = tokio::task::spawn_blocking(move || advertised_wss_url(&socket, host.as_ref()));
    let url = url.await.map_err(|why| refused(why.to_string(), ""))?;
    let url = url.map_err(|why| refused(why, "start the server in paired mode first"))?;
    let at = url.ok_or_else(|| {
        let why = "the server listens nowhere that a browser of another computer reaches";
        let remedy = "start it with `--listen ADDRESS:PORT`, or name its address with `--host`";
        refused(why, remedy)
    })?;
    let tokens = crate::commands::pair::tokens_path();
    let ends = Timestamp::now() + SignedDuration::from_secs(lasts.secs_i64());
    let made = mint_share_link(&tokens, to, ends);
    let made = made.map_err(|why| refused(format!("could not make a link: {why}"), ""))?;
    let link = link_to(&at.url, "token", made.secret());
    if server.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "link": link,
            "credential_id": made.id,
            "name": name,
            "expires_at": ends.to_string(),
        })));
    }
    outln!("{link}");
    says_how_it_opens(&at, is_own, |host| {
        format!("run `phux share link {name} --host {host}`")
    });
    info!("whoever has this link sees {name} until {ends}, and can change nothing");
    info!("`phux pair revoke {}` ends it before", made.id);
    Ok(ExitCode::SUCCESS)
}

/// A public certificate without the rest of its chain looks like a company's.
const WHOLE_CHAIN: &str = "if a public authority issued it, its file lacks the rest of the chain";

/// Say what keeps a browser from opening a link to there, and what helps. `again`
/// says how to make it with another address.
pub(crate) fn says_how_it_opens(at: &Advertised, is_own: bool, again: impl Fn(&str) -> String) {
    let bound = at.bound;
    let config = phux_config::loader::load_from(&phux_config::loader::config_path());
    let browser = config.map_or_default(|config| config.browser);
    let opens = opens(&at.url, certificate::pin(&browser));
    if let Some(why) = opens.why_not() {
        warn!("{why}");
        let helps = match opens {
            Opens::WhereKnown => vec![WHOLE_CHAIN.to_owned()],
            _ => helps(&browser, at, is_own, &again),
        };
        for help in helps {
            info!("{help}");
        }
    }
    if !is_own && bound.ip().is_loopback() {
        warn!(
            "phux listens on {bound} alone, where it may let in whoever comes, without a link: \
             let nothing pass others on to it, but have phux listen on another address"
        );
    }
    info!(
        "their browser may ask whether link.phux.computer may reach devices on their network: without a yes \
         it does not get here"
    );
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
pub(crate) fn link_to(url: &str, kind: &str, secret: &str) -> String {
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

/// What is in some blocks reaches past them.
fn shows_more(name: &str, class: &wire::Open<wire::ControlClass>) -> String {
    let what = match class {
        wire::Open::Known(wire::ControlClass::Page) => "a web page, as it is with your logins",
        wire::Open::Known(wire::ControlClass::Window) => "a window of an application",
        wire::Open::Known(wire::ControlClass::Display) => {
            "a whole screen, with every application on it"
        }
        wire::Open::Unknown(_) => "more than this phux knows",
    };
    format!("{name} shows {what}: whoever has the link sees all of that, live")
}

impl Server {
    /// The block or the session of that name. When there are both it is not
    /// guessed: a session shows more.
    async fn shown_by(&mut self, name: &str) -> Result<(LinkTo, Option<String>), Refusal> {
        let broken = || refused("the server gave it no key", "");
        let session = self.session(name).await?;
        let blocks = self.called(name).await?;
        let Some(session) = session else {
            let found = self.block(name).await?;
            if found.block.host != self.host().await?.host {
                let why = format!("{name} is on another computer");
                return Err(refused(why, "make the link there"));
            }
            let key = ResourceKey::new(*found.block.block.as_bytes());
            let to = key.map(LinkTo::Block).ok_or_else(broken)?;
            let Some(flavor) = self.declared(&found).await? else {
                let why = format!("what {name} shows is not known now: its creator is away");
                return Err(refused(
                    why,
                    "start it first, so that you know what you share",
                ));
            };
            let mut classes = flavor
                .outputs
                .iter()
                .filter_map(|one| one.watch.class.as_ref());
            let warning = classes.next().map(|class| shows_more(name, class));
            return Ok((to, warning));
        };
        if let Some(block) = blocks.first() {
            let at = block.alias.0;
            let why = format!("{name} is both a session and @{at} in one");
            let remedy = "give the number of the block, or `phux rename` one of them";
            return Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                why,
                remedy,
                EXIT_USAGE,
            ));
        }
        let key = SessionKey::new(*session.session.key.as_bytes());
        let to = key.map(LinkTo::Session).ok_or_else(broken)?;
        let more = format!(
            "{name} is a session: whoever has the link also sees what is opened or shared there \
             later"
        );
        Ok((to, Some(more)))
    }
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

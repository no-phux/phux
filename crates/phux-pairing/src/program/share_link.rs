//! `share-link`: the link of `phux share link` (`docs/security.md#share-links`).
//!
//! The command line finds what is meant and asks the person; here are the keys,
//! the certificate and the addresses. The link is a secret: it is in the answer
//! and nowhere else.

use std::path::PathBuf;
use std::process::ExitCode;

use jiff::{SignedDuration, Timestamp};
use phux_config::machine_policy::Feature;
use phux_edge::auth::{LinkTo, mint_share_link};
use phux_protocol::ids::{ResourceKey, SessionKey};
use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, fails};
use crate::commands::json_err::{CliError, codes};
use crate::commands::locked::locked;
use crate::commands::pair::{PairHost, advertised_wss_url, how_it_opens, link_to, tokens_path};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// The longest that a link lasts, as `phux share link --ttl` has it.
const MOST_SECS: i64 = 24 * 60 * 60;

/// What a link is made of.
struct Asked {
    /// The server's own socket, which knows where it listens.
    socket: PathBuf,
    to: LinkTo,
    secs: i64,
    /// What the person calls it.
    called: String,
    host: Option<String>,
}

impl Asked {
    fn of(mut words: Words) -> Result<Self, String> {
        let socket = PathBuf::from(words.needs("--socket")?);
        let secs = words.needs("--secs")?.parse().ok();
        let host = words.value("--host")?;
        let to = match (words.value("--block")?, words.value("--session")?) {
            (Some(key), None) => ResourceKey::parse(&key).map(LinkTo::Block),
            (None, Some(key)) => SessionKey::parse(&key).map(LinkTo::Session),
            _ => return Err("`share-link` takes one of `--block` and `--session`".to_owned()),
        };
        let called = words.one("what it is called")?;
        Ok(Self {
            socket,
            to: to.ok_or("that is not the key of a block or a session")?,
            secs: secs
                .filter(|secs| (1..=MOST_SECS).contains(secs))
                .ok_or("a link lasts from a second to a day")?,
            called,
            host,
        })
    }
}

pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let asked = Asked::of(words)?;
    let says = |no: CliError, exit| fails(no.code, &no.message, &no.remedy, exit);
    if let Some(no) = locked(Feature::Pairing) {
        return Ok(says(no, EXIT_FAILURE));
    }
    Ok(made(&asked).unwrap_or_else(|no| says(no, EXIT_USAGE)))
}

fn made(asked: &Asked) -> Result<ExitCode, CliError> {
    let no = |why: String, helps: &str| CliError::new(codes::USAGE_ERROR, why, helps);
    let host = asked.host.as_deref().map(str::parse::<PairHost>);
    let host = host
        .transpose()
        .map_err(|why| no(format!("--host: {why}"), ""))?;
    let at = advertised_wss_url(&asked.socket, host.as_ref())
        .map_err(|why| no(why, "start the server in paired mode first"))?
        .ok_or_else(|| {
            no(
                "the server listens nowhere that a browser of another computer reaches".to_owned(),
                "start it with `--listen ADDRESS:PORT`, or name its address with `--host`",
            )
        })?;
    let ends = Timestamp::now() + SignedDuration::from_secs(asked.secs);
    let made = mint_share_link(&tokens_path(), asked.to, ends)
        .map_err(|why| no(format!("could not make a link: {why}"), ""))?;
    let says: Vec<_> = how_it_opens(&at, host.is_none(), |host| {
        format!("run `phux share link {} --host {host}`", asked.called)
    })
    .into_iter()
    .map(|(how, line)| (how.label(), line))
    .collect();
    Ok(answers(&json!({
        "link": link_to(&at.url, "token", made.secret()),
        "credential_id": made.id,
        "expires_at": ends.to_string(),
        "says": says,
    })))
}

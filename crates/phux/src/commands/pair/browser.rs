//! `phux pair --only BLOCK --browser`: a link that one person opens in a
//! browser, with no phux of their own (`docs/security.md#guests-in-a-browser`).

use std::path::Path;
use std::process::ExitCode;

use jiff::Timestamp;
use phux_client_runtime::pairing::CONNECT_URI_PREFIX;
use phux_server::workload::WorkloadPaths;
use phux_server::workload::tickets::{self, MintedTicket, TAB_SECONDS};
use serde_json::json;

use super::guest::{self, Whom};
use super::paired_mode::refuse;
use super::{Advertised, Expiry, PairHost, advertised_wss_url, format_rfc3339};
use crate::commands::two::says_how_it_opens;

/// What the command was given.
pub(super) struct Asked<'a> {
    pub(super) whom: &'a Whom,
    pub(super) socket: &'a Path,
    pub(super) tokens: &'a Path,
    pub(super) host: Option<&'a PairHost>,
    pub(super) expires: Option<Expiry>,
    pub(super) yes: bool,
    pub(super) json: bool,
}

/// Make the link and show it once. Nothing is made before all is settled.
pub(super) fn run(asked: &Asked<'_>) -> ExitCode {
    asked.link().unwrap_or_else(|code| code)
}

impl Asked<'_> {
    fn link(&self) -> Result<ExitCode, ExitCode> {
        let refused = |why: String| refuse(self.json, &why);
        let registry = WorkloadPaths::from_env().registry;
        let invite = self.whom.invite();
        tickets::may_in_browser(&registry, invite.may).map_err(|why| refused(why.to_string()))?;
        let seconds = self.expires.map_or(TAB_SECONDS, |said| said.secs_i64());
        if seconds > TAB_SECONDS {
            let why = "a guest in a browser comes for a day at most: `--expires 24h` or less";
            return Err(refused(why.to_owned()));
        }
        let at = advertised_wss_url(self.socket, self.host).map_err(refused)?;
        let at = at
            .filter(|at| at.url.starts_with("wss://"))
            .ok_or_else(|| {
                refused(
                "the server listens nowhere that a browser of another computer reaches; start it \
                 with `--listen ADDRESS:PORT`, or name its wss:// address with `--host`"
                    .to_owned(),
            )
            })?;
        self.whom.may_type(self.yes, self.json)?;

        let ticket = tickets::DEFAULT_TICKET_SECONDS;
        let made = tickets::invite_to_browser(&registry, self.tokens, invite, seconds, ticket);
        let made = made.map_err(|why| refused(why.to_string()))?;
        let ends = Timestamp::now().as_second().saturating_add(seconds);
        Ok(self.shows(&at, &made, ends))
    }

    fn shows(&self, at: &Advertised, made: &MintedTicket, ends: i64) -> ExitCode {
        // After `#`, which a browser sends to nobody.
        let link = format!(
            "{CONNECT_URI_PREFIX}?url={}#ticket={}",
            at.url, made.secret_hex
        );
        if self.json {
            return crate::output::json(&json!({
                "schema_version": 1,
                "link": link,
                "guest_id": made.id,
                "only": guest::document(self.whom),
                "link_expires_at": when(made.expires_at),
                "expires_at": when(ends),
            }));
        }
        outln!("{link}");
        says_how_it_opens(at, self.host.is_none(), |host| {
            format!("make this link again with `--host {host}`")
        });
        info!(
            "it opens {}, once and in one tab, until {}",
            guest::opens(self.whom),
            when(made.expires_at)
        );
        info!(
            "they can come back in that tab until {}; `phux pair revoke {}` ends it before",
            when(ends),
            made.id
        );
        ExitCode::SUCCESS
    }
}

fn when(seconds: i64) -> String {
    Timestamp::from_second(seconds).map_or_else(|_| seconds.to_string(), format_rfc3339)
}

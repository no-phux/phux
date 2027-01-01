//! What gives somebody a way in: tickets and bearers.

use jiff::{SignedDuration, Timestamp};
use phux_edge::auth::{self, MintedCredential};
use phux_edge::workload::PAIRED_DEVICE_SCOPE;
use phux_edge::workload::tickets::{self, Invite, May, MintedTicket};
use serde_json::json;

use super::{Desk, Guest, Mint, No, Said, Ticket, no};
use crate::commands::pair::{STARTS_FOR_SECONDS, format_rfc3339};

const NOT_SYNCED: &str =
    "credential is active, but the store directory could not be synced; do not retry pairing";

fn after(seconds: u32) -> Timestamp {
    Timestamp::now() + SignedDuration::from_secs(seconds.into())
}

impl Desk {
    pub(super) fn ticket(&self, ask: &Ticket) -> Said {
        self.allowed()?;
        let made = match &ask.guest {
            None => tickets::mint_ticket(
                &self.tickets(),
                vec![PAIRED_DEVICE_SCOPE.to_owned()],
                tickets::DEFAULT_CREDENTIAL_SECONDS,
                tickets::DEFAULT_TICKET_SECONDS,
            )
            .map_err(|why| no(format!("could not mint an enrollment ticket: {why}")))?,
            Some(guest) => self.invited(ask, guest)?,
        };
        Ok(json!({ "id": made.id, "secret": made.secret_hex, "expires_at": made.expires_at }))
    }

    fn invited(&self, ask: &Ticket, guest: &Guest) -> Result<MintedTicket, No> {
        let registry = &self.paths.registry;
        let whom = Invite {
            host: guest.host,
            block: guest.block,
            called: guest.called.clone(),
            may: guest.may,
            name: guest.name.clone(),
        };
        let usual = match guest.may {
            _ if ask.browser => tickets::TAB_SECONDS,
            May::Start => STARTS_FOR_SECONDS,
            May::Look | May::Type => tickets::DEFAULT_CREDENTIAL_SECONDS,
        };
        let lasts = ask.lasts.map_or(usual, i64::from);
        let waits = tickets::DEFAULT_TICKET_SECONDS;
        Ok(if ask.browser {
            tickets::invite_to_browser(registry, &ask.tokens, &whom, lasts, waits)?
        } else {
            tickets::invite(registry, &whom, lasts, waits)?
        })
    }

    /// The bearer of a link. Without it nobody gets the link, so its ticket
    /// goes too.
    pub(super) fn mint(&self, ask: &Mint) -> Said {
        self.allowed()?;
        let ends = ask.expires_in.map(after);
        let first_use_by = ask.first_use_in.map(after);
        let made = Self::bearer(ask, ends, first_use_by).map_err(|why| {
            self.withdraws(ask);
            no(format!("failed to mint token: {why}"))
        })?;
        let mut warnings = Vec::new();
        if !made.is_durable() {
            warnings.push(NOT_SYNCED.to_owned());
        }
        if ask.guest
            && let Some(ticket) = &ask.ticket
            && let Err(why) = tickets::guest_came_with(&self.paths.registry, ticket, &made.id)
        {
            warnings.push(format!(
                "the list of guests does not name the token of this link: {why}"
            ));
        }
        if ask.confirm
            && let Err(why) = self.hold(ask, &made.id)
        {
            let taken_back = auth::revoke_credential(&ask.tokens, &made.id);
            self.withdraws(ask);
            let mut why = format!("could not hold the link for confirmation: {}", why.message);
            if let Err(stays) = taken_back {
                why = format!("{why}; and its token {} is not revoked: {stays}", made.id);
            }
            return Err(no(why));
        }
        Ok(json!({
            "id": made.id,
            "generation": made.generation,
            "token": made.secret(),
            "expires_at": ends.map(format_rfc3339),
            "first_use_by": first_use_by.map(format_rfc3339),
            "warnings": warnings,
        }))
    }

    fn bearer(
        ask: &Mint,
        ends: Option<Timestamp>,
        first_use_by: Option<Timestamp>,
    ) -> Result<MintedCredential, auth::AuthError> {
        let replace = ask.replace.as_deref();
        if replace.is_none() && ends.is_none() && first_use_by.is_none() {
            return auth::mint_token(&ask.tokens);
        }
        auth::mint_terminal_credential(&ask.tokens, replace, ends, first_use_by)
    }

    /// Nothing opens with the link until the person says yes to its claim.
    fn hold(&self, ask: &Mint, bearer: &str) -> Result<(), No> {
        let ticket = ask
            .ticket
            .as_deref()
            .ok_or_else(|| no("it has no ticket"))?;
        auth::hold_credential(&ask.tokens, bearer, true)?;
        Ok(tickets::require_confirmation(
            &self.tickets(),
            ticket,
            bearer,
        )?)
    }

    /// It ends by itself soon, if this fails too.
    fn withdraws(&self, ask: &Mint) {
        let Some(ticket) = &ask.ticket else { return };
        drop(if ask.guest {
            tickets::end_guest(&self.paths.registry, &ask.tokens, ticket)
        } else {
            tickets::revoke_ticket(&self.tickets(), ticket)
        });
    }
}

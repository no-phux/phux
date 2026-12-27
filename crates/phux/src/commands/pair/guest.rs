//! `phux pair --only BLOCK`: a link for one person and one block.

use std::path::Path;
use std::process::ExitCode;

use phux_server::workload::WorkloadPaths;
use phux_server::workload::tickets::{self, Guest, GuestState, Invite, May, MintedTicket};
use usage::ValueEnum;

use super::format_rfc3339;
use crate::commands::two;

/// What a guest may do: `--may`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum MayArg {
    Look,
    Type,
    Start,
}

impl From<MayArg> for May {
    fn from(may: MayArg) -> Self {
        match may {
            MayArg::Look => Self::Look,
            MayArg::Type => Self::Type,
            MayArg::Start => Self::Start,
        }
    }
}

/// Whom to invite to the block that `only` means now, on the server at `socket`.
pub(super) fn invite(
    only: &str,
    may: MayArg,
    name: Option<String>,
    socket: &Path,
) -> Result<Invite, ExitCode> {
    let (block, called) = two::guests_block(only, may == MayArg::Start, socket)?;
    Ok(Invite {
        host: block.host,
        block: block.block,
        called,
        may: may.into(),
        name,
    })
}

/// How long a key that starts things lasts, if nobody says. It is used by
/// programs, which nobody watches.
const STARTS_FOR_SECONDS: i64 = 30 * 24 * 60 * 60;

/// Mint the ticket of a guest, whose credential lasts until `until` or a year,
/// or a month if it starts things.
pub(super) fn mint(whom: &Invite, until: Option<jiff::Timestamp>) -> Result<MintedTicket, String> {
    let now = jiff::Timestamp::now().as_second();
    let unsaid = match whom.may {
        May::Look | May::Type => tickets::DEFAULT_CREDENTIAL_SECONDS,
        May::Start => STARTS_FOR_SECONDS,
    };
    let seconds = until.map_or(unsaid, |until| until.as_second().saturating_sub(now));
    let registry = WorkloadPaths::from_env().registry;
    tickets::invite(&registry, whom, seconds, tickets::DEFAULT_TICKET_SECONDS)
        .map_err(|why| why.to_string())
}

/// The link with this ticket has that token.
pub(super) fn came_with(ticket: &MintedTicket, bearer: &str) -> Result<(), String> {
    let registry = WorkloadPaths::from_env().registry;
    tickets::guest_came_with(&registry, &ticket.id, bearer).map_err(|why| why.to_string())
}

/// What the link lets them do, in words.
pub(super) fn opens(whom: &Invite) -> String {
    let does = match whom.may {
        May::Look => "see it",
        May::Type => "see it and type into it, as you do",
        May::Start => "see it and start again what is in it now, and nothing else",
    };
    format!("only {}: whoever pairs may {does}", whom.called)
}

/// Everybody who was invited to one block.
pub(super) fn all() -> Result<Vec<Guest>, String> {
    tickets::guests(&WorkloadPaths::from_env().registry).map_err(|why| why.to_string())
}

fn when(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds).map_or_else(|_| seconds.to_string(), format_rfc3339)
}

pub(super) fn rows(guests: &[Guest]) -> serde_json::Value {
    let rows = guests.iter().map(|guest| {
        serde_json::json!({
            "id": guest.id,
            "name": guest.name,
            "block": guest.block,
            "called": guest.called,
            "may": guest.may.as_str(),
            "status": guest.state.as_str(),
            "expires_at": when(guest.until),
            "credential_id": guest.credential,
            "bearer_id": guest.bearer,
        })
    });
    rows.collect()
}

pub(super) fn list(guests: &[Guest]) {
    if guests.is_empty() {
        return;
    }
    outln!();
    outln!(
        "{:<12}  {:<24}  {:<24}  {:<5}  STATUS",
        "GUEST",
        "NAME",
        "BLOCK",
        "MAY"
    );
    for guest in guests {
        let until = match guest.state {
            GuestState::Invited | GuestState::Active => format!(" (until {})", when(guest.until)),
            GuestState::Expired | GuestState::Revoked => String::new(),
        };
        outln!(
            "{:<12}  {:<24}  {:<24}  {:<5}  {}{until}",
            guest.id,
            guest.name,
            guest.called,
            guest.may.as_str(),
            guest.state.as_str()
        );
    }
}

/// Take back what the guest `id` has.
pub(super) fn revoke(tokens: &Path, id: &str, json: bool) -> ExitCode {
    let found = all().and_then(|guests| {
        let guest = guests.into_iter().find(|guest| guest.id == id);
        guest.ok_or_else(|| format!("no link or guest is called {id}"))
    });
    let guest = match found {
        Ok(guest) => guest,
        Err(why) => {
            error!("pair revoke: {why}");
            return ExitCode::FAILURE;
        }
    };
    let ended = tickets::end_guest(&WorkloadPaths::from_env().registry, id);
    // Alone it opens nothing, but it is of no use to anybody now.
    if let Some(bearer) = &guest.bearer
        && let Err(why) = phux_server::auth::revoke_credential(tokens, bearer)
    {
        tracing::debug!(%why, "the token of a guest was not revoked");
    }
    match ended {
        Err(why) => {
            error!("pair revoke: {why}");
            ExitCode::FAILURE
        }
        Ok(newly) if json => crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "revoke",
            "credential_id": id,
            "newly_revoked": newly,
        })),
        Ok(true) => {
            outln!(
                "Revoked {}: {} is closed to them now.",
                guest.name,
                guest.called
            );
            ExitCode::SUCCESS
        }
        Ok(false) => {
            outln!("{} was revoked already.", guest.name);
            ExitCode::SUCCESS
        }
    }
}

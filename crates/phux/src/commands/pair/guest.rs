//! `phux pair --only BLOCK`: a link for one person and one block.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_protocol::v2::host::Reviewed;
use phux_server::workload::WorkloadPaths;
use phux_server::workload::tickets::{self, Guest, GuestState, Invite, May, MintedTicket};
use serde_json::{Value, json};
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

/// Whom to invite, and what they start.
#[derive(Debug)]
pub(super) struct Whom {
    invite: Invite,
    socket: PathBuf,
    /// Read once the link is made. From then on nobody else changes it.
    starts: OnceCell<Reviewed>,
}

/// Whom to invite to the block that `only` means now, on the server at `socket`.
pub(super) fn invite(
    only: &str,
    may: MayArg,
    name: Option<String>,
    socket: &Path,
) -> Result<Whom, ExitCode> {
    let (block, called) = two::guests_block(only, may == MayArg::Start, socket)?;
    Ok(Whom {
        invite: Invite {
            host: block.host,
            block: block.block,
            called,
            may: may.into(),
            name,
        },
        socket: socket.to_owned(),
        starts: OnceCell::new(),
    })
}

/// How long a key that starts things lasts, if nobody says. It is used by
/// programs, which nobody watches.
const STARTS_FOR_SECONDS: i64 = 30 * 24 * 60 * 60;

/// Mint the ticket of a guest, whose credential lasts until `until` or a year,
/// or a month if it starts things. There is none for what can't be shown.
pub(super) fn mint(whom: &Whom, until: Option<jiff::Timestamp>) -> Result<MintedTicket, String> {
    let now = jiff::Timestamp::now().as_second();
    let unsaid = match whom.invite.may {
        May::Look | May::Type => tickets::DEFAULT_CREDENTIAL_SECONDS,
        May::Start => STARTS_FOR_SECONDS,
    };
    let seconds = until.map_or(unsaid, |until| until.as_second().saturating_sub(now));
    let registry = WorkloadPaths::from_env().registry;
    let ticket = tickets::DEFAULT_TICKET_SECONDS;
    let ticket = tickets::invite(&registry, &whom.invite, seconds, ticket);
    let ticket = ticket.map_err(|why| why.to_string())?;
    if whom.invite.may == May::Start {
        match two::what_starts(whom.invite.block, &whom.socket) {
            Ok(read) => drop(whom.starts.set(read)),
            Err(why) => {
                let called = &whom.invite.called;
                tickets::end_guest(&registry, &ticket.id).map_err(|why| why.to_string())?;
                return Err(format!(
                    "no link, as it can't be shown what {called} runs: {why}"
                ));
            }
        }
    }
    Ok(ticket)
}

/// The link with this ticket has that token.
pub(super) fn came_with(ticket: &MintedTicket, bearer: &str) -> Result<(), String> {
    let registry = WorkloadPaths::from_env().registry;
    tickets::guest_came_with(&registry, &ticket.id, bearer).map_err(|why| why.to_string())
}

/// What the link lets them do, for `--json`.
pub(super) fn document(whom: &Whom) -> Value {
    let Invite {
        block, called, may, ..
    } = &whom.invite;
    let mut document = json!({ "block": block, "called": called, "may": may.as_str() });
    if let Some(read) = whom.starts.get() {
        document["runs"] = json!({
            "argv": read.argv,
            "directory": read.directory,
            "env_names": read.env_names,
            "note": read.note,
        });
    }
    document
}

/// What they start, in lines for a person.
pub(super) fn runs(whom: &Whom) -> Vec<String> {
    whom.starts.get().map(two::what_it_runs).unwrap_or_default()
}

/// What the link lets them do, in words.
pub(super) fn opens(whom: &Whom) -> String {
    let whom = &whom.invite;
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

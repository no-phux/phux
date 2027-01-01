//! `phux pair --only BLOCK`: a link for one person and one block.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_edge::workload::WorkloadPaths;
use phux_edge::workload::tickets::{self, Guest, GuestState, Invite, May, MintedTicket};
use phux_protocol::v2::host::Reviewed;
use serde_json::{Value, json};
use usage::ValueEnum;

use super::present::format_rfc3339;
use crate::commands::around::{Invited, around};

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
    /// Whether what they type is said, and never run.
    is_chat: bool,
    /// Whether nobody asks from inside of a block.
    is_outside: bool,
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
    let Invited {
        block,
        called,
        is_chat,
        is_outside,
    } = around().invited(only, may == MayArg::Start, socket)?;
    Ok(Whom {
        invite: Invite {
            host: block.host,
            block: block.block,
            called,
            may: may.into(),
            name,
        },
        is_chat,
        is_outside,
        socket: socket.to_owned(),
        starts: OnceCell::new(),
    })
}

impl Whom {
    pub(super) const fn invite(&self) -> &Invite {
        &self.invite
    }

    /// Have the owner say yes to a link with which whoever has it, and no more
    /// than that, runs commands as they do. A program in a block can't say it.
    pub(super) fn may_type(&self, yes: bool, json: bool) -> Result<(), ExitCode> {
        if self.invite.may != May::Type || self.is_chat {
            return Ok(());
        }
        let called = &self.invite.called;
        if !self.is_outside {
            let why = format!(
                "whoever has such a link types into {called} as you, and only a person may say \
                 so: run this in a terminal that is not in phux"
            );
            return Err(super::paired_mode::refuse(json, &why));
        }
        let action = format!(
            "make a link with which whoever has it types into {called} and runs commands there as \
             you"
        );
        crate::commands::consent::confirmed_for(json, yes, &action)
    }
}

/// How long a key that starts things lasts, if nobody says. It is used by
/// programs, which nobody watches.
pub(crate) const STARTS_FOR_SECONDS: i64 = 30 * 24 * 60 * 60;

/// Mint the ticket of a guest, whose credential lasts until `until` or a year,
/// or a month if it starts things. There is none for what can't be shown.
pub(super) fn mint(
    whom: &Whom,
    tokens: &Path,
    until: Option<jiff::Timestamp>,
) -> Result<MintedTicket, String> {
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
        match around().starts(whom.invite.block, &whom.socket) {
            Ok(read) => drop(whom.starts.set(read)),
            Err(why) => {
                let called = &whom.invite.called;
                tickets::end_guest(&registry, tokens, &ticket.id).map_err(|why| why.to_string())?;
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
            "whole": read.whole,
        });
    }
    document
}

/// What they start, in lines for a person.
pub(super) fn runs(whom: &Whom) -> Vec<String> {
    whom.starts.get().map_or_else(Vec::new, super::what_it_runs)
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

/// The same of a link for a browser.
pub(super) fn shows(whom: &Whom) -> String {
    let does = match (whom.invite.may, whom.is_chat) {
        (May::Look | May::Start, _) => "",
        (May::Type, true) => " and writes in it",
        (May::Type, false) => " and types into it, as you do",
    };
    format!("whoever opens it first sees {}{does}", whom.invite.called)
}

/// Everybody who was invited to one block.
pub(super) fn all(tokens: &Path) -> Result<Vec<Guest>, String> {
    tickets::guests(&WorkloadPaths::from_env().registry, tokens).map_err(|why| why.to_string())
}

fn when(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds).map_or_else(|_| seconds.to_string(), format_rfc3339)
}

pub(crate) fn rows(guests: &[Guest]) -> serde_json::Value {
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
    let found = all(tokens).and_then(|guests| {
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
    let ended = tickets::end_guest(&WorkloadPaths::from_env().registry, tokens, id);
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

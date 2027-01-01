//! `phux host` — one namespace over the two machine registries (ADR-0066,
//! ADR-0122).
//!
//! `--role remote` (default) operates on `[[remote]]`, servers this machine
//! dials; `--role satellite` on `[[satellites]]`, peers a hub dials for its
//! users. Storage stays split along that trust direction; everything delegates to
//! [`super::remote`] and [`super::satellite`].
//!
//! `phux host add [USER@]HOST` sets a machine up over ssh end to end
//! (`super::enroll::enroll_over_ssh`); `NAME ENDPOINT` or an endpoint URI
//! registers credentials minted elsewhere.
//!
//! `host ls --json` emits `{"schema_version":1,"hosts":[...],"local":{...}}`;
//! each host carries its endpoint, pins, credential paths (never key bytes),
//! and resolved `color` (built in `list.rs`). `host add --json` and `host
//! renew --json` wrap one host under `"host"` beside an `"enrollment"` object.
//! `host rm --json` emits `{"schema_version":1,"removed":{"name":..,"role":..}}`.
//!
//! `phux host renew NAME` gives a remote that was added over ssh a new key with
//! the rights of the old one, in whose place it goes (`enroll::take_place`).
//! `phux host upgrade [NAME]` moves remotes whose QUIC route answers onto
//! it ([`super::remote_target::upgrade_to_quic`]); `--json` emits
//! `{"schema_version":1,"hosts":[{"name","status","previous_endpoint",
//! "endpoint","candidate","error"}]}`.
//! Failures follow the shared JSON error contract in [`super::json_err`].

use std::process::ExitCode;

use usage::ValueEnum;

mod add;
mod add_code;
mod add_mode;
mod add_ssh;
mod args;
mod color;
mod discover;
mod enrollment;
mod fixes;
mod hub;
mod list;
mod manage;
mod renew;
/// Run `phux host` as parsed.
pub fn run(args: crate::commands::HostArgs) -> ExitCode {
    let crate::commands::HostArgs { action } = args;
    run_host(&action)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_add;

use add::run_add;
pub(crate) use add::{add_failure_error, hardware_key_ready};
pub use add_code::read_link;
pub(crate) use add_ssh::provisioned_phux;
pub use args::HostAction;
use discover::run_discover;
pub(crate) use enrollment::{
    EnrollmentReport, PreviousEnrollment, Ready, Route, enroll_remote_over_ssh, pin,
    previous_enrollment, ready_in,
};
pub(crate) use inbound::{TicketMode, joins, revoke_satellite, ticket};
use list::run_list;
use manage::{run_attach, run_enabled, run_remove, run_rename, run_show};
pub(crate) use renew::{new_key, settle_renewed};
use renew::{run_renew, run_upgrade};

pub(crate) mod inbound;
pub use fixes::fix_from_here;
pub use hub::{HubReload, LocalHub};

/// Which machine registry a `phux host` operation applies to: the flag names
/// the trust direction, the verb stays one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum HostRole {
    /// A server this machine attaches to — a `[[remote]]` entry.
    Remote,
    /// A peer this hub dials for its users — a `[[satellites]]` entry.
    Satellite,
}

impl HostRole {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Satellite => "satellite",
        }
    }

    const fn other(self) -> Self {
        match self {
            Self::Remote => Self::Satellite,
            Self::Satellite => Self::Remote,
        }
    }

    /// The `--role` flag to paste into a remedy, empty for the default.
    const fn flag(self) -> &'static str {
        match self {
            Self::Remote => "",
            Self::Satellite => " --role satellite",
        }
    }
}

pub(crate) fn run_host(action: &HostAction) -> ExitCode {
    match action {
        HostAction::Add {
            target,
            endpoint,
            opts,
        } => run_add(target, endpoint.as_deref(), opts),
        HostAction::List { role, json } => run_list(*role, json.json),
        HostAction::Discover { login, json } => run_discover(*login, json.json),
        HostAction::Remove { name, role, json } => run_remove(name, *role, json.json),
        HostAction::Show { name, role, json } => run_show(name, *role, json.json),
        HostAction::Rename {
            name,
            new_name,
            role,
            json,
        } => run_rename(name, new_name, *role, json.json),
        HostAction::Color {
            args,
            local,
            role,
            json,
        } => color::run_color(args, *local, *role, json.json),
        HostAction::Renew {
            name,
            remote_phux,
            hardware_key,
            json,
        } => run_renew(name, remote_phux, *hardware_key, json.json),
        HostAction::Upgrade { name, json } => run_upgrade(name.as_deref(), json.json),
        HostAction::Attach { name } => run_attach(name),
        HostAction::Enable { name, json } => run_enabled(name, true, json.json),
        HostAction::Disable { name, json } => run_enabled(name, false, json.json),
        HostAction::Ticket {
            name,
            hub,
            expires_in,
            mail_only,
            share_only,
            json,
        } => inbound::run_ticket(
            name,
            hub.as_deref(),
            expires_in.secs_i64() / 60,
            inbound::TicketMode::from_flags(*mail_only, *share_only),
            json.json,
        ),
        HostAction::Join {
            code,
            mail_only,
            share_only,
            json,
        } => inbound::run_join(code, *mail_only, *share_only, json.json),
        HostAction::Minimal { args } => moved_minimal(args),
    }
}

/// `phux host minimal ...`, now an integration script, which takes the same
/// verbs and flags but `--json`.
fn moved_minimal(args: &[String]) -> ExitCode {
    let json = args.iter().any(|arg| arg == "--json");
    let rest: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--json")
        .collect();
    let err = super::json_err::CliError::new(
        super::json_err::codes::USAGE_ERROR,
        "`phux host minimal` moved to integrations/minimal",
        format!(
            "run `bun integrations/minimal/phux-minimal.ts {}` from a phux checkout",
            if rest.is_empty() {
                "setup".to_owned()
            } else {
                rest.join(" ")
            }
        ),
    );
    super::json_err::emit(json, &err, 2)
}

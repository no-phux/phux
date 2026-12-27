//! `phux rm`, `relaunch`, `restore`, `mv` into a session, and `rename` of a
//! pane: the organization verbs, over
//! [`phux_client::org`].
//!
//! Each verb resolves its target to one session or resource record: a key
//! prefix (`^ab23cd`) against the records, a session name against the
//! session records, and every other selector against a fresh snapshot, then
//! to the record executing as the one Terminal it names. Every verb needs a
//! server that advertises `ORGANIZATION`.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_client::org::{self, CommittedDocument, KeyMatch, KeyNames, OrgError, OrgInventory};
use phux_client::selector::Selector;
use phux_protocol::wire::frame::{OrgFilter, ResourceRecord, SessionRecord};

use crate::commands::ctx;
use crate::commands::json_err::{CliError, Refusal, codes};
use crate::commands::server_target::ServerSpec;
use crate::output::quoted;

mod reboot;
mod targeting;
pub(crate) use reboot::run_reboot_check;
pub(crate) use targeting::resolve;
use targeting::{key_text, records};

/// Run `body` on a fresh connection to the server `socket` names.
fn run_on<F>(socket: Option<PathBuf>, verb: &str, json: bool, body: F) -> ExitCode
where
    F: AsyncFnOnce(&mut Connection) -> Result<ExitCode, Refusal>,
{
    run_on_server(ServerSpec::local(socket), verb, json, body)
}

/// Run `body` on a fresh connection to the server `spec` names, local or
/// `--remote`.
fn run_on_server<F>(spec: ServerSpec, verb: &str, json: bool, body: F) -> ExitCode
where
    F: AsyncFnOnce(&mut Connection) -> Result<ExitCode, Refusal>,
{
    ctx::run(spec, verb, json, |ctx| {
        ctx.rt.block_on(async {
            let mut conn = ctx.connect(verb).await?;
            body(&mut conn).await
        })
    })
}

#[cfg(test)]
mod tests;

//! The records of a 1.x server, for `phux doctor --reboot`.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_client::org::{self, KeyNames, OrgError, OrgInventory};
use phux_protocol::wire::frame::{OrgFilter, ResourceRecord};

use crate::commands::ctx;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::server_target::ServerSpec;

mod reboot;
mod targeting;
pub(crate) use reboot::run_reboot_check;
use targeting::records;

/// Run `body` on a fresh connection to the server `socket` names.
fn run_on<F>(socket: Option<PathBuf>, verb: &str, json: bool, body: F) -> ExitCode
where
    F: AsyncFnOnce(&mut Connection) -> Result<ExitCode, Refusal>,
{
    ctx::run(ServerSpec::local(socket), verb, json, |ctx| {
        ctx.rt.block_on(async {
            let mut conn = ctx.connect(verb).await?;
            body(&mut conn).await
        })
    })
}

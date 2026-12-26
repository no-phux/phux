//! `phux relaunch` on a 2.0 server.

use std::process::ExitCode;

use phux_client_core::blocks::Request;
use serde_json::json;

use super::{Done, Refusal, Two, codes};
use crate::commands::RelaunchArgs;
use crate::exit_codes::EXIT_FAILURE;

/// `--approve-raw` has nothing to approve here: what a block runs is in its
/// record, and no template has to admit it.
pub(super) async fn run(mut two: Two, args: RelaunchArgs) -> Done {
    let target = &args.target;
    let key = two.block_in_view(target).await?;
    let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
    let block = two.view()?.block(key).ok_or_else(gone)?;
    let (at, seen) = (format!("@{}", block.alias.0), block.revision);
    two.link.done(&Request::run_again(key, seen, None)).await?;
    if two.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "verb": "relaunch",
            "target": target,
            "key": format!("^{key}"),
            "terminal_id": at,
        })));
    }
    outln!("relaunched {target} as {at}");
    Ok(ExitCode::SUCCESS)
}

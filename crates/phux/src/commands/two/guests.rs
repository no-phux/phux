//! Which block a guest is invited to.

use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_core::block::{Block, BlockKey, BlockRef, OnEnd, Reach};
use phux_protocol::v2::host::Reviewed;

use super::{EXIT_USAGE, Refusal, Two, codes};
use crate::exit_codes::EXIT_FAILURE;

/// The block that `target` means on the server at `socket`, and what a person
/// calls it. It has to be one that others can be let into from here, and with
/// `starts` one that is still there when its program has ended.
pub(crate) fn guests_block(
    target: &str,
    starts: bool,
    socket: &Path,
) -> Result<(BlockRef, String), ExitCode> {
    let (runtime, two) = super::there(socket.to_owned(), false)?;
    let found = two.and_then(|mut two| runtime.block_on(block(&mut two, target, starts)));
    runtime.shutdown_background();
    found.map_err(|refusal| refusal.emit(crate::json_output_requested()))
}

/// What runs when `block` is started now, on the server at `socket`.
pub(crate) fn what_starts(block: BlockKey, socket: &Path) -> Result<Reviewed, String> {
    let silent = |_| "phux's server does not answer".to_owned();
    let (runtime, two) = super::there(socket.to_owned(), false).map_err(silent)?;
    let read = two.and_then(|mut two| runtime.block_on(reads(&mut two, block)));
    runtime.shutdown_background();
    read.map_err(|refusal| refusal.err.message)
}

async fn reads(two: &mut Two, block: BlockKey) -> Result<Reviewed, Refusal> {
    let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
    let key = two.block_in_view(&format!("^{block}")).await?;
    let row = two.view()?.block(key).cloned().ok_or_else(gone)?;
    let read = two.review(&row).await?;
    read.map_err(|(code, why)| Refusal::new(code, why, "", EXIT_FAILURE))
}

async fn block(two: &mut Two, target: &str, starts: bool) -> Result<(BlockRef, String), Refusal> {
    let refused = |message: String, remedy: &str| {
        Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_USAGE)
    };
    let found = two.block(target).await?;
    let called = found.name.as_ref().map_or_else(
        || format!("@{}", found.alias.0),
        |name| format!("{} (@{})", crate::human::printable(name), found.alias.0),
    );
    if found.block.host != two.link.host().await?.host {
        let message = format!("{called} lives on another computer");
        return Err(refused(message, "run `phux pair --only` there"));
    }
    let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
    let session = same(&found.session).map_err(LinkError::from)?;
    two.link.watch(session).await?;
    let view = two.link.mirror().view();
    let row = view.and_then(|view| view.block(key));
    if row.map(|row| row.reach) != Some(Reach::Granted) {
        let message = format!("{called} is only for you, so nobody can be invited to it");
        return Err(refused(message, ""));
    }
    let can_start = |row: &Block| row.on_end == OnEnd::Keep && row.facts.can_run_again;
    if starts && !row.is_some_and(can_start) {
        let message = format!("{called} can't be started again once its program has ended");
        let remedy = "`phux spawn --retain -- COMMAND` makes one that stays";
        return Err(refused(message, remedy));
    }
    let host = same(&found.block.host).map_err(LinkError::from)?;
    Ok((BlockRef { host, block: key }, called))
}

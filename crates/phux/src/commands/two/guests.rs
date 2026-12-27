//! Which block a guest is invited to.

use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_core::block::{BlockKey, BlockRef, Reach};

use super::{EXIT_USAGE, Refusal, Two, codes};

/// The block that `target` means on the server at `socket`, and what a person
/// calls it. It has to be one that others can be let into from here.
pub(crate) fn guests_block(target: &str, socket: &Path) -> Result<(BlockRef, String), ExitCode> {
    let (runtime, two) = super::there(socket.to_owned(), false)?;
    let found = two.and_then(|mut two| runtime.block_on(block(&mut two, target)));
    runtime.shutdown_background();
    found.map_err(|refusal| refusal.emit(crate::json_output_requested()))
}

async fn block(two: &mut Two, target: &str) -> Result<(BlockRef, String), Refusal> {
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
    let reach = view
        .and_then(|view| view.block(key))
        .map(|block| block.reach);
    if reach != Some(Reach::Granted) {
        let message = format!("{called} is only for you, so nobody can be invited to it");
        return Err(refused(message, ""));
    }
    let host = same(&found.block.host).map_err(LinkError::from)?;
    Ok((BlockRef { host, block: key }, called))
}

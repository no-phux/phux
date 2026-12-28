//! Which block a guest is invited to.

use std::path::Path;
use std::process::ExitCode;

use phux_chat::CREATOR;
use phux_client::blocks::{Asker, LinkError, same};
use phux_client::own_pane::{self, OwnPane};
use phux_core::block::{Block, BlockKey, BlockRef, OnEnd, Reach};
use phux_protocol::v2::host::Reviewed;

use super::{EXIT_USAGE, Refusal, Two, codes};
use crate::exit_codes::EXIT_FAILURE;

/// A block that somebody is to be invited to.
pub(crate) struct Invited {
    pub(crate) block: BlockRef,
    /// What a person calls it.
    pub(crate) called: String,
    /// Whether what is typed there is said, and never run.
    pub(crate) is_chat: bool,
    /// Whether this runs in no block of that server, and was started in none.
    pub(crate) is_outside: bool,
}

/// The block that `target` means on the server at `socket`, and what a person
/// calls it. It has to be one that others can be let into from here, and with
/// `starts` one that is still there when its program has ended.
pub(crate) fn guests_block(target: &str, starts: bool, socket: &Path) -> Result<Invited, ExitCode> {
    let (runtime, two) = super::there(socket.to_owned(), false)?;
    let found = two.and_then(|mut two| runtime.block_on(block(&mut two, target, starts)));
    runtime.shutdown_background();
    let mut found = found.map_err(|refusal| refusal.emit(crate::json_output_requested()))?;
    // The server takes a program that has left its block for no block's.
    found.is_outside &= own_pane::resolve(socket) == OwnPane::None;
    Ok(found)
}

/// What runs when `block` is started now, on the server at `socket`.
pub(crate) fn what_starts(block: BlockKey, socket: &Path) -> Result<Reviewed, String> {
    let silent = |_| "phux's server does not answer".to_owned();
    let (runtime, two) = super::there(socket.to_owned(), false).map_err(silent)?;
    let read = two.and_then(|mut two| runtime.block_on(reads(&mut two, block)));
    runtime.shutdown_background();
    let read = read.map_err(|refusal| refusal.err.message)?;
    if read.is_cut {
        return Err(
            "it is too long to read, so make it shorter or put it in a script file".to_owned(),
        );
    }
    Ok(read)
}

async fn reads(two: &mut Two, block: BlockKey) -> Result<Reviewed, Refusal> {
    let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
    let key = two.block_in_view(&format!("^{block}")).await?;
    let row = two.view()?.block(key).cloned().ok_or_else(gone)?;
    let read = two.review(&row).await?;
    read.map_err(|(code, why)| Refusal::new(code, why, "", EXIT_FAILURE))
}

async fn block(two: &mut Two, target: &str, starts: bool) -> Result<Invited, Refusal> {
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
    Ok(Invited {
        block: BlockRef { host, block: key },
        called,
        is_chat: two.row(&found).await?.creator.as_deref() == Some(CREATOR),
        is_outside: matches!(
            two.link.asker(),
            Asker::NoBlock {
                credential: None,
                ..
            }
        ),
    })
}

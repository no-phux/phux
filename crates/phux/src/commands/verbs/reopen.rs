//! `phux reopen`.

use std::process::ExitCode;

use phux_client_core::blocks::{Request, SessionView};
use phux_core::OperationId;
use phux_core::block::PendingClose;

use super::{Done, EXIT_FAILURE, LinkError, Refusal, Server};

/// What an undo brings back.
struct Closed {
    close: OperationId,
    asked: u64,
    /// The first block of it, `@N`.
    at: Option<String>,
}

pub(super) async fn run(mut server: Server) -> Done {
    let last = last(&mut server).await?;
    // Without one the server says that there is nothing to undo.
    let close = last.as_ref().map(|last| last.close);
    let undone = server.link.done(&Request::undo_close(close)).await;
    undone.map_err(refused)?;
    let at = last.and_then(|last| last.at);
    if server.json {
        let reopened = serde_json::json!({ "terminal_id": at });
        return Ok(crate::output::json(&reopened));
    }
    outln!("{}", at.as_deref().unwrap_or("reopened"));
    Ok(ExitCode::SUCCESS)
}

/// Nothing to reopen exits 1, as `phux reopen --help` says.
fn refused(why: LinkError) -> Refusal {
    let nothing = matches!(&why, LinkError::Refused(failed)
        if failed.refusal.as_ref().is_some_and(|why| why.reason == "nothing_to_undo"));
    let mut refusal = Refusal::from(why);
    if nothing {
        refusal.exit = EXIT_FAILURE;
    }
    refusal
}

/// The close that was asked for last, in any session here.
async fn last(server: &mut Server) -> Result<Option<Closed>, Refusal> {
    let host = server.host().await?;
    let mut last: Option<Closed> = None;
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        server.watch(line).await?;
        // A session may go while the others are read.
        let Some(view) = server.link.mirror().view() else {
            continue;
        };
        let newest = view.closes().max_by_key(|close| close.asked.0);
        let newer = |close: &&PendingClose| {
            let than = last.as_ref();
            than.is_none_or(|last| close.asked.0 > last.asked)
        };
        if let Some(close) = newest.filter(newer) {
            last = Some(closed(view, close));
        }
    }
    Ok(last)
}

fn closed(view: &SessionView, close: &PendingClose) -> Closed {
    let blocks = view.takes_along(close.target).ends;
    let first = blocks.first().and_then(|key| view.block(*key));
    Closed {
        close: close.close,
        asked: close.asked.0,
        at: first.map(|block| format!("@{}", block.alias.0)),
    }
}

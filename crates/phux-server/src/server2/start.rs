//! What a server does once when it starts: it starts again what ended with
//! the one before, does what it is asked for first, and ends itself when
//! nobody comes.

use std::path::PathBuf;
use std::time::Duration;

use phux_core::block::{BlockKey, Op, Opaque};
use tokio::net::UnixListener;
use tokio_util::sync::CancellationToken;

use super::Error;
use super::agents::Agents;
use super::handover::until;
use super::host::Host;
use super::place::Address;
use super::terminal::{Terminals, starts_by_itself};

/// How long the creators that are built in have to be there.
const THERE_WITHIN: Duration = Duration::from_secs(5);

/// What one server is to do that another is not.
#[derive(Debug, Default)]
pub struct Start {
    /// Where it is found, if not at [`SOCKET`](super::SOCKET) in its
    /// directory.
    pub socket: Option<PathBuf>,
    /// What it does before anyone can reach it, with the options of new
    /// blocks.
    pub first: Option<(Op, Vec<Opaque>)>,
    /// Whether what ended with the server before is started again, if it is
    /// of a kind that starts by itself.
    pub again: bool,
    /// Whether shells are to be login shells, because nobody logged in before
    /// this server was started.
    pub login: bool,
    /// How long it stays when no client is there.
    pub alone_for: Option<Duration>,
}

/// Do what `start` says, and only then listen. `ended` are the blocks whose run
/// ended with the server before.
pub(super) async fn cold(
    host: &Host,
    start: Start,
    ended: Vec<BlockKey>,
    address: &Address,
) -> Result<UnixListener, Error> {
    let ended = if start.again { ended } else { Vec::new() };
    begin(host, start.first, ended).await;
    address.listen().await
}

async fn begin(host: &Host, first: Option<(Op, Vec<Opaque>)>, ended: Vec<BlockKey>) {
    let own = [Terminals::name(), Agents::name()];
    let is_there = || host.with(|server, _| own.iter().all(|name| server.registry.is_ready(name)));
    if !until(THERE_WITHIN, is_there).await {
        tracing::error!("a creator that is built in is not there");
        return;
    }
    for block in ended {
        again(host, block);
    }
    if let Some((op, options)) = first
        && let Err(why) = host.with(|server, now| server.settle(&op, options, now))
    {
        tracing::warn!(%why, "what was to be there first is not");
    }
}

fn again(host: &Host, block: BlockKey) {
    let done = host.with(|server, now| {
        let kept = server.known.block(block)?;
        let op = starts_by_itself(&kept.made_by).then_some(Op::RunAgain {
            block,
            expected: kept.revision,
            options_digest: None,
        })?;
        Some(server.settle(&op, Vec::new(), now))
    });
    if let Some(Err(why)) = done {
        tracing::warn!(%why, "a block was not started again");
    }
}

/// End the server once no client was there for `within`, whatever runs in it.
pub(super) async fn alone(host: Host, within: Duration, stop: CancellationToken) {
    let mut clients = host.with(|server, _| server.count.subscribe());
    while clients.wait_for(|count| *count == 0).await.is_ok() {
        let comes = clients.wait_for(|count| *count > 0);
        if tokio::time::timeout(within, comes).await.is_err() {
            tracing::info!(?within, "nobody was there; the server ends");
            return stop.cancel();
        }
    }
}

//! What a server does once when it starts: it does what it is asked for first,
//! and ends itself when nobody comes.

use std::path::PathBuf;
use std::time::Duration;

use phux_core::block::{Op, Opaque};
use tokio::net::UnixListener;
use tokio_util::sync::CancellationToken;

use super::Error;
use super::host::{Host, Server};
use super::place::Address;
use super::terminal::Terminals;

/// How long the creator that is built in has to be there.
const THERE_WITHIN: Duration = Duration::from_secs(5);

/// What one server is to do that another is not.
#[derive(Debug, Default)]
pub struct Start {
    /// Where it is found, if not at [`SOCKET`](super::SOCKET) in its
    /// directory.
    pub socket: Option<PathBuf>,
    /// What it does before anyone can reach it, with the options of new
    /// blocks. A server that has sessions from before does nothing.
    pub first: Option<(Op, Vec<Opaque>)>,
    /// Whether what ended with the server before is started again, unless
    /// its creator says that a person has to agree.
    pub again: bool,
    /// Whether shells are to be login shells, because nobody logged in before
    /// this server was started.
    pub login: bool,
    /// How long it stays when no client is there.
    pub alone_for: Option<Duration>,
}

/// Do what is to be done first. A program that this starts may call the server at
/// once: its address is there by then, and it waits until the first is done.
pub(super) async fn cold(
    host: &Host,
    first: Option<(Op, Vec<Opaque>)>,
    address: &Address,
) -> Result<UnixListener, Error> {
    let listener = address.listen().await?;
    let terminals = Terminals::name();
    // The intake is there before anyone made a session.
    let is_new = host.with(|server, _| {
        let model = server.registry.model();
        model.sessions().all(|one| one.key == model.intake())
    });
    let is_there = |server: &Server| server.registry.is_ready(&terminals);
    if !host.until(THERE_WITHIN, is_there).await {
        tracing::error!("the creator of terminals is not there");
    } else if is_new
        && let Some((op, options)) = first
        && let Err(why) = host.with(|server, now| server.settle(&op, options, now))
    {
        tracing::warn!(%why, "what was to be there first is not");
    }
    Ok(listener)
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

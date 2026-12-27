//! Which protocol the other computer speaks, when it does not say.

use std::path::Path;
use std::pin::Pin;

use phux_client::attach::connection;
use phux_client::blocks::Runs;
use phux_client_runtime::dial::DIAL_TIMEOUT;
use phux_config::socket::default_socket_path;

use super::{asked_at, target};

/// Whether the server on the computer behind the way at `socket` is a 1.x one.
/// For when it hung up, which over QUIC is all that is heard of its refusal.
/// Not asked by who has a 1.x server here, whose verbs do for that one.
pub(crate) async fn is_old(socket: &Path) -> bool {
    let there = asked_at(socket).filter(|_| !Runs::at(&default_socket_path()).is_other());
    let Some(Ok(there)) = there.map(|computer| target(&computer)) else {
        return false;
    };
    // Every verb awaits this, so its type is not to grow theirs.
    let asks: Pin<Box<dyn Future<Output = bool> + Send>> = Box::pin(async move {
        match there.plan().await {
            Ok(dial) => connection::is_old(&dial, "phux", DIAL_TIMEOUT).await,
            Err(_) => false,
        }
    });
    tokio::time::timeout(DIAL_TIMEOUT, asks)
        .await
        .unwrap_or(false)
}

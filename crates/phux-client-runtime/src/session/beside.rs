//! The 2.0 server beside a 1.x one: where a client is taken that the 1.x one
//! turned away.

use std::time::Duration;

use bytes::Bytes;
use phux_protocol::v2::FromServer;
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ErrorCode;

use super::Session;
use crate::Target;
use crate::connection::io::{Io, LinkError};
use crate::reconnect::is_fatal_refusal;

/// How long it may take: it is on a computer that has just answered.
const WITHIN: Duration = Duration::from_secs(3);

/// Whether `said`, the first that came, may be all that a 1.x server has for a
/// client of 2.0. Over QUIC it hangs up before its refusal is out. One that
/// refuses the key would do so beside it too.
pub(super) fn may_be_old(said: &Result<Option<Vec<Bytes>>, LinkError>) -> bool {
    match said {
        Ok(Some(frames)) => is_refusal(frames),
        Err(LinkError::Ws(why) | LinkError::Closed(why)) => !is_fatal_refusal(why),
        Ok(None) | Err(_) => true,
    }
}

fn is_refusal(frames: &[Bytes]) -> bool {
    // Empty ones are a WebSocket's proof of life.
    let first = frames.iter().find(|frame| !frame.is_empty());
    matches!(
        first.map(FromServer::decode),
        Some(Ok(FromServer::Client(ToClient::Failed(no)))) if no.code == ErrorCode::VersionIncompatible
    )
}

/// Say `hello` at `target`. The link and what came first on it, or `None` if no
/// server there takes this client.
pub(super) async fn greet(target: &Target, hello: &[Bytes]) -> Option<(Io, Vec<Bytes>)> {
    let greeted = async {
        let dial = target.plan().await.ok()?;
        let mut link = Session::dial(&dial).await.ok()?.link;
        link.write_frames(hello).await.ok()?;
        loop {
            let frames = link.read_frames().await.ok()??;
            if is_refusal(&frames) {
                return None;
            }
            if frames.iter().any(|frame| !frame.is_empty()) {
                return Some((link, frames));
            }
        }
    };
    // Boxed: a dial is long.
    tokio::time::timeout(WITHIN, Box::pin(greeted)).await.ok()?
}

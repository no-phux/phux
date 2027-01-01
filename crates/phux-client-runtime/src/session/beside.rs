//! The 2.0 server beside a 1.x one: where a client is taken that the 1.x one
//! turned away. And what a 1.x one meant that hung up without a word.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::FromServer;
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::wire::frame::ErrorCode;

use super::{Session, control_caps};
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

impl Target {
    /// The refusal that a client of 2.0 did not get, if a 1.x server is here.
    /// Over QUIC that one hangs up before it is out, which looks like a lost
    /// connection. So it is asked as a 1.x client would ask, and only one that
    /// takes that is old.
    pub async fn unheard_refusal(&self) -> Option<Bytes> {
        let asked = Box::pin(Session::connect_target(
            self,
            "phux-version".to_owned(),
            control_caps(),
        ));
        let session = tokio::time::timeout(WITHIN, asked).await.ok()?.ok()?;
        let major = session.server()?.protocol.0;
        let _ = tokio::time::timeout(WITHIN, session.shutdown()).await;
        let mut frame = BytesMut::new();
        Failed {
            request_id: None,
            code: ErrorCode::VersionIncompatible,
            message: format!("server requires {major}.x; update the phux server"),
            refusal: None,
            outcome: None,
            operation: None,
        }
        .encode(&mut frame)
        .ok()?;
        Some(frame.freeze())
    }
}

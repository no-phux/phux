//! The program that is installed now takes the server's place.

use std::path::Path;
use std::time::Duration;

use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{Ends, JSON, UPGRADE, UpgradeAnswer, UpgradeAsked};

use super::{Link, LinkError};

const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What became of [`upgrade`].
#[derive(Debug)]
pub enum Upgraded {
    /// The new server is up, with everything that ran.
    Done,
    /// Nothing happened: these would end, and not all of them may.
    Ends(Vec<Ends>),
    /// The new program could not start after all, and the old server goes on.
    Failed,
}

/// Ask the server on `socket` for it, and wait for the new one. Only what is
/// in `may_end` may end with the old one.
///
/// # Errors
///
/// [`LinkError`]. A server that goes on as it was said why.
pub async fn upgrade(socket: &Path, may_end: &[wire::BlockKey]) -> Result<Upgraded, LinkError> {
    let mut link = Link::connect(socket, "phux").await?;
    let before = link.server();
    let asked = UpgradeAsked {
        may_end: may_end.to_vec(),
    };
    let asked = serde_json::to_vec(&asked).map_err(|why| nonsense(&why))?;
    let args = wire::Opaque::new(JSON, asked);
    let answer = link.call(wire::Target::Host, UPGRADE, args, false).await?;
    let answer: UpgradeAnswer =
        serde_json::from_slice(&answer.bytes).map_err(|why| nonsense(&why))?;
    if !answer.began {
        return Ok(Upgraded::Ends(answer.ends));
    }
    // It hears nobody new until it is replaced, or was not. The socket stays
    // open all that time, so one that can't be reached has ended, and one that
    // is slow to answer has much to take over.
    drop(link);
    loop {
        match Link::connect(socket, "phux").await {
            Ok(link) if link.server() != before => return Ok(Upgraded::Done),
            Ok(_) => return Ok(Upgraded::Failed),
            Err(why) if !why.is_lost() || has_ended(&why) => return Err(why),
            // The one that was replaced may have taken it.
            Err(_) => tokio::time::sleep(LOOK_AGAIN).await,
        }
    }
}

/// Nobody has the socket open.
fn has_ended(why: &LinkError) -> bool {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    matches!(why, LinkError::Unreached(why) if matches!(why.kind(), ConnectionRefused | NotFound))
}

fn nonsense(why: &serde_json::Error) -> LinkError {
    LinkError::Nonsense(why.to_string())
}

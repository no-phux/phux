//! The program that is installed now takes the server's place, or the server
//! reads the person's config again.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{Ends, JSON, RELOAD, UPGRADE, UpgradeAnswer, UpgradeAsked};

use super::{Link, LinkError};

/// How long the new server has to be there.
const BACK_WITHIN: Duration = Duration::from_secs(15);
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What became of [`upgrade`].
#[derive(Debug)]
pub enum Upgraded {
    /// The new server is up, with everything that ran.
    Done,
    /// Nothing happened: these would end, and not all of them may.
    Ends(Vec<Ends>),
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
    // It hears nobody new until it is replaced, or was not.
    drop(link);
    let until = Instant::now() + BACK_WITHIN;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, Link::connect(socket, "phux")).await {
            Ok(Ok(link)) if link.server() != before => return Ok(Upgraded::Done),
            Ok(Ok(_)) => {
                let why = "the upgrade failed at its end, and the server goes on as it was";
                return Err(LinkError::Nonsense(why.to_owned()));
            }
            // The one that was replaced may have taken it.
            Ok(Err(why)) if !why.is_lost() || Instant::now() >= until => return Err(why),
            Ok(Err(_)) => tokio::time::sleep(LOOK_AGAIN).await,
            Err(_) => {
                let why = "the new server does not answer";
                return Err(LinkError::Over(Some(why.to_owned())));
            }
        }
    }
}

/// Tell the server on `socket` to read the person's config again.
///
/// # Errors
///
/// [`LinkError`].
pub async fn reload(socket: &Path) -> Result<(), LinkError> {
    let mut link = Link::connect(socket, "phux").await?;
    let args = wire::Opaque::new(JSON, b"null".to_vec());
    link.call(wire::Target::Host, RELOAD, args, false)
        .await
        .map(drop)
}

fn nonsense(why: &serde_json::Error) -> LinkError {
    LinkError::Nonsense(why.to_string())
}

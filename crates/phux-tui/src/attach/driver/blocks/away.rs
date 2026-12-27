//! Coming back to a server that went away.

use std::path::PathBuf;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_core::SessionKey;
use tokio::time::{Instant, sleep, timeout};

/// What came of it.
pub(super) enum Back {
    /// Here it is, with the session's records.
    Here(Box<Link>),
    /// The server is there and the session is not.
    NoSession,
    /// The server stayed away.
    Gone,
    /// It is there and will not have this client, or is no such server.
    Not(LinkError),
}

/// The least time between two tries.
const AGAIN: Duration = Duration::from_millis(200);
/// How long one try may take.
pub(super) const TRY: Duration = Duration::from_secs(5);

/// Try until a server answers, at most so long.
pub(super) async fn rejoin(socket: PathBuf, session: SessionKey, patience: Duration) -> Back {
    let end = Instant::now() + patience;
    while Instant::now() < end {
        let come = async {
            let mut link = Link::connect(&socket, "phux").await.map_err(Back::Not)?;
            match link.watch(session).await {
                Ok(()) => Ok(link),
                Err(LinkError::Refused(_)) => Err(Back::NoSession),
                Err(why) => Err(Back::Not(why)),
            }
        };
        match timeout(TRY, come).await {
            Ok(Ok(link)) => return Back::Here(Box::new(link)),
            Ok(Err(Back::Not(why))) if why.is_lost() => {}
            Ok(Err(other)) => return other,
            Err(_) => {}
        }
        sleep(AGAIN).await;
    }
    Back::Gone
}

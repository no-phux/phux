//! Who is at the other end of a connection on this computer.

use std::io;

use phux_protocol::policy::PeerIdentity;
use tokio::net::UnixStream;

use crate::auth::ConnectionIdentity;
use crate::transport::peer_identity_from_uds;

/// Who is at the other end, as the kernel says it. `None` for another user, who
/// is not let in.
pub(super) fn own_peer(stream: &UnixStream) -> Option<ConnectionIdentity> {
    let peer = peer_identity_from_uds(stream);
    if let Err(error) = &peer
        && has_left(error)
    {
        // Such as `phux server --ensure`, which only looks whether we answer.
        tracing::debug!("a peer left before it was taken");
        return None;
    }
    let own = peer
        .ok()
        .filter(|peer| is_of(peer, nix::unistd::geteuid().as_raw()));
    if own.is_none() {
        tracing::warn!("someone else tried to connect");
    }
    own.map(ConnectionIdentity::from)
}

/// macOS doesn't say who was at the other end once they hung up.
fn has_left(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotConnected
}

const fn is_of(peer: &PeerIdentity, user: u32) -> bool {
    peer.uid == user
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn another_user_is_nobody_here() -> io::Result<()> {
        let (here, _there) = UnixStream::pair()?;
        let own = own_peer(&here).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(own.peer.pid, Some(std::process::id()));
        assert!(!is_of(&own.peer, own.peer.uid + 1));
        Ok(())
    }

    /// What `phux server --ensure` and other probes do. It was logged as
    /// another user who tried to connect.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_probe_that_hung_up_is_not_another_user() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("s");
        let listener = tokio::net::UnixListener::bind(&path)?;
        drop(UnixStream::connect(&path).await?);
        let (here, _) = listener.accept().await?;
        let left = peer_identity_from_uds(&here).err();
        assert!(left.as_ref().is_some_and(has_left), "{left:?}");
        assert!(own_peer(&here).is_none());
        Ok(())
    }
}

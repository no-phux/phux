//! A mirror outlives its server's upgrade: a hot swap closes every
//! connection, and the resumed image keeps the mirror's document under the
//! same id with no producer. The mirror redials and publishes again, which
//! makes it the document's producer once more.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::attach::{AttachError, connection::Connection};
use phux_client::tree::{self, Intent, TreeError};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;

/// The first redial's delay; each failure doubles it up to [`MAX_DELAY`].
const FIRST_DELAY: Duration = Duration::from_millis(250);
const MAX_DELAY: Duration = Duration::from_secs(5);
/// How long the server may stay away before the mirror gives up.
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);

/// Whether `err` lost the connection, so a redial may cure it.
const fn lost(err: &TreeError) -> bool {
    matches!(err, TreeError::Protocol(attach) if attach.is_transport_loss())
}

/// Dial `socket` until the server answers, backing off; `None` after
/// [`GIVE_UP_AFTER`] or on Ctrl-C.
#[allow(clippy::future_not_send, reason = "the CLI runtime is single-threaded")]
async fn redial(socket: &Path) -> Option<Connection> {
    eprintln!("the server closed the connection; redialing");
    let give_up = Instant::now() + GIVE_UP_AFTER;
    let mut delay = FIRST_DELAY;
    while Instant::now() < give_up {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return None,
            () = tokio::time::sleep(delay) => {}
        }
        if let Ok(conn) = super::connect_socket(socket).await {
            return Some(conn);
        }
        delay = (delay * 2).min(MAX_DELAY);
    }
    None
}

/// A producer's connection and the intents collected from it.
pub(super) struct Publisher {
    pub(super) conn: Connection,
    pub(super) intents: Vec<Intent>,
    socket: PathBuf,
}

#[allow(clippy::future_not_send, reason = "the CLI runtime is single-threaded")]
impl Publisher {
    pub(super) async fn connect(socket: PathBuf, json: bool) -> Result<Self, ExitCode> {
        let conn = super::dial(&socket, json).await?;
        Ok(Self {
            conn,
            intents: Vec::new(),
            socket,
        })
    }

    /// Retry a publish after a transport loss; this re-adopts the document.
    pub(super) async fn publish(
        &mut self,
        resource: &ResourceId,
        bytes: &[u8],
    ) -> Result<(), TreeError> {
        loop {
            match tree::publish_collecting(
                &mut self.conn,
                resource,
                bytes.to_vec(),
                &mut self.intents,
            )
            .await
            {
                Err(err) if lost(&err) => self.conn = redial(&self.socket).await.ok_or(err)?,
                other => return other.map(drop),
            }
        }
    }

    /// Collect the next intent. `None` means the connection was replaced,
    /// so the caller may need to publish its last document again.
    pub(super) async fn receive(
        &mut self,
        frame: Result<FrameKind, AttachError>,
    ) -> Result<Option<FrameKind>, TreeError> {
        match frame {
            Ok(frame) => {
                self.intents.extend(tree::intent(&frame));
                Ok(Some(frame))
            }
            Err(err) if err.is_transport_loss() => {
                self.conn = redial(&self.socket).await.ok_or(err)?;
                Ok(None)
            }
            Err(err) => Err(err.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use phux_client::attach::AttachError;

    use super::*;

    #[test]
    fn only_a_lost_connection_is_redialed() {
        assert!(lost(&TreeError::Protocol(AttachError::Disconnected)));
        assert!(!lost(&TreeError::Protocol(AttachError::Protocol(
            "bad".into()
        ))));
        assert!(!lost(&TreeError::NotProducer("no".into())));
    }
}

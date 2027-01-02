//! A server on another machine, for a client or a verb that only knows Unix
//! sockets.
//!
//! The launcher listens on a private socket and dials the server anew for
//! each connection the client makes there, so the client reconnects and its
//! `phux --socket` runs work as they do on this machine. Transports, pins,
//! tokens and keys stay in this process; the client sees frames alone.

use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_client::attach::{AttachError, Dial};
use phux_client_runtime::Target;
use phux_client_runtime::session::{Relayed, Session};
use phux_config::socket::{LINE_TWO_SOCKET, temp_dir_for_socket};
use tokio::net::{UnixListener, UnixStream};
use tokio::task::JoinSet;

use super::far::tried;
use super::lost::Lost;

/// How long the client's last frames, its leaving above all, may take to
/// reach the server once it has ended.
pub(super) const LAST_FRAMES: Duration = Duration::from_secs(2);

/// Why no connection to the server can be had any more.
pub(super) enum Ending {
    /// Nothing ever came from it. Who began the attach knows what to say and
    /// what to repair.
    NeverAttached(AttachError),
    /// It turned this client away for good.
    Over(Lost),
}

/// The socket and the connections made through it. Dropping it removes the
/// socket and cuts what is left of them.
pub(super) struct Bridge {
    place: Place,
    listener: UnixListener,
    dial: Dial,
    /// Where a 2.0 server is while a 1.x one has the port of `dial`, or had it.
    beside: Option<Target>,
    /// Made before the client started, and its first to use.
    first: Option<Session>,
    links: JoinSet<Relayed>,
    answered: bool,
}

impl Bridge {
    /// `first` is a connection over `dial` that nothing was said on yet.
    pub(super) fn open(dial: &Dial, beside: Option<Target>, first: Session) -> io::Result<Self> {
        let (place, listener) = Place::new()?;
        Ok(Self {
            place,
            listener,
            dial: dial.clone(),
            beside,
            first: Some(first),
            links: JoinSet::new(),
            answered: false,
        })
    }

    pub(super) fn socket(&self) -> &Path {
        &self.place.socket
    }

    pub(super) const fn through(&self) -> &'static str {
        self.dial.transport_name()
    }

    /// Carry connections until the server is of no more use. Cancel-safe.
    pub(super) async fn ended(&mut self) -> Ending {
        loop {
            tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, _)) => self.carry(stream),
                    Err(error) => {
                        tracing::warn!(%error, "the attach's socket did not accept");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                },
                Some(Ok(relayed)) = self.links.join_next(), if !self.links.is_empty() => {
                    if let Some(ending) = self.judge(relayed) {
                        return ending;
                    }
                }
            }
        }
    }

    fn carry(&mut self, stream: UnixStream) {
        // The directory keeps others out already.
        let me = rustix::process::geteuid().as_raw();
        if !stream.peer_cred().is_ok_and(|peer| peer.uid() == me) {
            tracing::warn!("refused another user on the attach's socket");
            return;
        }
        let first = self.first.take();
        let dial = self.dial.clone();
        let beside = self.beside.clone();
        self.links.spawn(async move {
            let session = match first {
                Some(session) => Ok(session),
                None => Box::pin(Session::dial_or_beside(&dial, beside.as_ref())).await,
            };
            match session {
                Ok(session) => session.relay(stream, beside).await,
                Err(failure) => Relayed {
                    answered: false,
                    failure: Some(failure),
                },
            }
        });
    }

    /// What one ended connection says of the next. `None`: the client may
    /// dial again.
    fn judge(&mut self, relayed: Relayed) -> Option<Ending> {
        self.answered |= relayed.answered;
        let failure = relayed.failure?;
        let last = self.dial.is_final(&failure);
        let error = AttachError::from(failure);
        if !relayed.answered {
            tried(&self.place.socket, &error);
        }
        if !self.answered && !matches!(error, AttachError::Disconnected) {
            return Some(Ending::NeverAttached(error));
        }
        if relayed.answered {
            tracing::info!(%error, "lost the server connection");
        } else {
            // A wait asks twice a second until the server is back.
            tracing::debug!(%error, "the server is still away");
        }
        last.map(|last| Ending::Over(Lost::of(last, error)))
    }

    /// Let what the client sent before it ended arrive.
    pub(super) async fn finish(mut self) {
        let _ = tokio::time::timeout(LAST_FRAMES, async {
            while self.links.join_next().await.is_some() {}
        })
        .await;
    }
}

/// A socket only this user can reach, in a directory of its own. Its name is
/// new every time: what a killed launcher left behind is never used again.
struct Place {
    dir: PathBuf,
    socket: PathBuf,
}

impl Place {
    fn new() -> io::Result<(Self, UnixListener)> {
        let own = PathBuf::from(format!("phux-{}", uuid::Uuid::new_v4().simple()));
        let dir = temp_dir_for_socket(&own.join(LINE_TWO_SOCKET)).join(own);
        // Fails on one that exists, so nobody can have prepared it.
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let place = Self {
            socket: dir.join(LINE_TWO_SOCKET),
            dir,
        };
        let listener = UnixListener::bind(&place.socket)?;
        std::fs::set_permissions(&place.socket, std::fs::Permissions::from_mode(0o600))?;
        Ok((place, listener))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_dir(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use super::Place;

    fn mode(path: &Path) -> std::io::Result<u32> {
        Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
    }

    #[tokio::test]
    async fn the_socket_is_the_users_alone_and_goes_with_the_attach() -> std::io::Result<()> {
        let (place, _listener) = Place::new()?;
        let (other, _other) = Place::new()?;
        assert_ne!(place.dir, other.dir);
        assert_eq!((mode(&place.dir)?, mode(&place.socket)?), (0o700, 0o600));
        let dir = place.dir.clone();
        drop(place);
        assert!(!dir.exists());
        Ok(())
    }
}

//! A session as a client would draw it that has no terminal of its own: for a
//! snapshot, and for a recording. It only looks. No block gets another size
//! for it, none counts as seen, and nothing reaches the clipboard.

use std::path::Path;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::wire::frame::ViewportInfo;
use tokio::time::{Instant, timeout_at};

use super::face::{Face, Fault};
use super::next::at;
use super::person::Person;
use super::{Place, broken};
use crate::attach::outcome::AttachError;

/// How long the first pictures may take. A creator has 10 s for one.
const DRAWS_WITHIN: Duration = Duration::from_secs(15);

/// See the [module](self).
#[expect(missing_debug_implementations, reason = "it holds terminals")]
pub struct Film {
    face: Face,
    /// When the first frame has to be there. `None` once it was.
    until: Option<Instant>,
}

impl Film {
    /// Look at a session, drawn in so many columns and rows, with the keyboard
    /// in `at` if that is there.
    ///
    /// # Errors
    ///
    /// [`AttachError`].
    pub async fn open(
        mut link: Link,
        socket: &Path,
        session: SessionKey,
        at: Option<BlockKey>,
        (cols, rows): (u16, u16),
    ) -> Result<Self, AttachError> {
        link.watch(session).await.map_err(broken)?;
        let place = Place {
            socket: socket.to_owned(),
            session,
            patience: Duration::ZERO,
        };
        let viewport = ViewportInfo::new(cols.max(1), rows.max(1));
        let mut face = Face::new(link, place, Person::read(), viewport);
        face.look_at(at);
        Ok(Self {
            face,
            until: Some(Instant::now() + DRAWS_WITHIN),
        })
    }

    /// The bytes of the next frame, which goes on from the one before. The
    /// first has the picture of every block in it. `None`: nothing is left to
    /// look at, or the server went away. Let a call come to its end: one that is
    /// dropped may take what it heard with it.
    ///
    /// # Errors
    ///
    /// [`AttachError`].
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, AttachError> {
        let frame = match self.until {
            Some(until) => {
                let frame = timeout_at(until, self.frame()).await;
                let late = "the blocks were not drawn in time";
                frame.map_err(|_| AttachError::Protocol(late.to_owned()))?
            }
            None => self.frame().await,
        };
        match frame {
            Ok(frame) => {
                self.until = None;
                Ok(frame)
            }
            Err(Fault::Link(why)) if why.is_lost() || matches!(why, LinkError::Dismissed) => {
                Ok(None)
            }
            Err(Fault::Link(why)) => Err(broken(why)),
            Err(Fault::Host(why)) => Err(why),
        }
    }

    async fn frame(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        let mut left = self.face.settled().await?;
        while left.is_none() {
            let waits = self.until.is_some() && !self.face.is_drawn();
            let due = self.face.due.filter(|_| !waits);
            let tick = self.face.bar.as_ref().map(|bar| bar.next);
            tokio::select! {
                heard = self.face.link.next() => left = self.face.heard(heard).await?,
                () = at(due) => return self.face.frame(),
                () = at(tick) => self.face.tick(),
            }
        }
        Ok(None)
    }
}

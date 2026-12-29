//! Carrying another client's connection: whole frames pass both ways
//! between a Unix socket and this session's link, unread. The client at the
//! socket negotiates for itself, so it needs neither this link's transport
//! nor its credentials.

use std::time::Duration;

use bytes::Bytes;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{Session, SessionError, beside};
use crate::Target;
use crate::connection::io::{Io, LinkError};
#[cfg(unix)]
use crate::connection::linked;

/// Batches read from the server and not yet taken by the client. Beyond
/// them the server is not read, which is how it learns to wait.
const WAITING_BATCHES: usize = 4;
/// How long an ended side may take over what was already sent to it.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// How a relayed connection ended.
#[derive(Debug)]
pub struct Relayed {
    /// The server sent at least one frame.
    pub answered: bool,
    /// Why the link ended; `None` when the client closed its side.
    pub failure: Option<SessionError>,
}

impl Session {
    /// Carry `client`, which has yet to say `HELLO`, until either side ends.
    /// Every frame the server sent before the link ended reaches the client
    /// first, and every one of the client's reaches the server. That a linked
    /// computer is not reached is no answer, but why the link ended.
    ///
    /// `beside` is where a 2.0 server is while a 1.x one has the port that was
    /// dialed ([`Target::beside_old`]). A client that is turned away here for
    /// its version is taken there, and sees nothing of it.
    ///
    /// Only for a session from [`Session::dial`]: after
    /// [`Session::negotiate`] the client's own `HELLO` would be a second one.
    pub async fn relay(mut self, client: UnixStream, mut beside: Option<Target>) -> Relayed {
        let mut near = Io::shared(client);
        let Some((mut from_client, mut to_client)) = near.stream_halves() else {
            return Relayed {
                answered: false,
                failure: None,
            };
        };
        let (queue, mut queued) = mpsc::channel::<Vec<Bytes>>(WAITING_BATCHES);
        // Apart from the reading below, so a client that writes a lot before
        // it reads cannot wait for itself.
        let mut deliver = std::pin::pin!(async move {
            while let Some(frames) = queued.recv().await {
                if to_client.write_batch(&frames).await.is_err() {
                    break;
                }
            }
        });
        let mut answered = false;
        let link = &mut self.link;
        let seen = &mut answered;
        let carry = async move {
            // A server that takes nothing more may still have said why. Only
            // reading tells, so its refusal is not lost to a failed write.
            let mut unsent: Option<(LinkError, Instant)> = None;
            // What the client said while no server has answered, to be said again.
            let mut hello: Vec<Bytes> = Vec::new();
            loop {
                let until = unsent.as_ref().map(|(_, until)| *until);
                tokio::select! {
                    asked = from_client.read_frames(), if unsent.is_none() => match asked {
                        Ok(Some(frames)) => {
                            if beside.is_some() {
                                hello.extend(frames.iter().cloned());
                            }
                            match link.write_frames(&frames).await {
                                Ok(()) => {}
                                Err(error @ LinkError::Write(_)) => {
                                    unsent = Some((error, Instant::now() + LAST_WORDS));
                                }
                                Err(error) => return Err(error.into()),
                            }
                        }
                        Ok(None) | Err(_) => return Ok(()),
                    },
                    () = tokio::time::sleep_until(until.unwrap_or_else(Instant::now)),
                        if until.is_some() =>
                    {
                        return Err(unsent.map_or(SessionError::Disconnected, |(error, _)| {
                            error.into()
                        }));
                    }
                    // The slot first: a batch that was read must have a place.
                    said = async { (queue.reserve().await, link.read_frames().await) } => {
                        let (Ok(slot), mut said) = said else { return Ok(()) };
                        if !hello.is_empty()
                            && beside::may_be_old(&said)
                            && let Some(target) = beside.take()
                            && let Some((there, first)) = beside::greet(&target, &hello).await
                        {
                            *link = there;
                            unsent = None;
                            said = Ok(Some(first));
                        }
                        let mut frames = said?.ok_or(SessionError::Disconnected)?;
                        // Empty ones are a WebSocket's proof of life.
                        frames.retain(|frame| !frame.is_empty());
                        #[cfg(unix)]
                        if !*seen && let Some(why) = frames.first().and_then(linked::unreached) {
                            return Err(SessionError::Unreachable(why));
                        }
                        if !frames.is_empty() {
                            *seen = true;
                            beside = None;
                            hello.clear();
                            slot.send(frames);
                        }
                    }
                }
            }
        };
        let ended: Result<(), SessionError> = tokio::select! {
            ended = carry => {
                let _ = tokio::time::timeout(LAST_WORDS, deliver).await;
                ended
            }
            () = &mut deliver => Ok(()),
        };
        if let Err(SessionError::Framing(violation)) = &ended {
            self.answer_framing_violation(*violation).await;
        }
        let _ = tokio::time::timeout(LAST_WORDS, self.shutdown()).await;
        Relayed {
            answered,
            failure: ended.err(),
        }
    }
}

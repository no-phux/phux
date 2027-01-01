//! A [`Way`]: the frames to and from the server, over whatever carries them.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use bytes::Bytes;
use phux_dial::hub::BESIDE_OLD;
use thiserror::Error;

use super::establish::{establish_or_beside, plan, sign_in};
use super::io::waits::Waits;
use super::io::{Io, LinkError, SEND_BUDGET};
use super::silence::diagnose;
use super::trace::phase;
use super::{ConnectionEnd, Target, Transport};
use crate::dial::{Dial, dial_message, timed_out};
use crate::reconnect::{NOT_LISTENING, is_fatal_refusal};

/// Why there is no [`Way`], or no more.
#[derive(Debug, Error)]
pub enum WayError {
    /// It is not reached, or broke. Another try may work.
    #[error(transparent)]
    Broke(#[from] io::Error),
    /// Those are no frames.
    #[error("{0}")]
    Nonsense(String),
    /// Trying again would not help: what this device shows is not taken.
    #[error("{0}")]
    Refused(String),
}

impl WayError {
    /// What to say on a phone when the computer answered the probe that
    /// follows a silent dial, so it is not asleep. `None`: that is not known.
    #[must_use]
    pub fn only_phux_is_silent(&self) -> Option<&'static str> {
        matches!(self, Self::Broke(why) if why.to_string().contains(NOT_LISTENING))
            .then_some("The computer answers, but phux does not")
    }

    fn broke(why: String) -> Self {
        Self::Broke(io::Error::other(why))
    }

    fn of(why: LinkError, name: &str) -> Self {
        match why {
            LinkError::Read(why) | LinkError::Write(why) => Self::Broke(why),
            LinkError::Framing(why) => Self::Nonsense(why.to_string()),
            LinkError::Ws(why) | LinkError::Closed(why) if is_fatal_refusal(&why) => {
                Self::Refused(dial_message(name, &why))
            }
            why => Self::broke(why.describe(name)),
        }
    }
}

/// What carries it, for the record.
const fn over(dial: &Dial) -> &'static str {
    match dial {
        Dial::Uds(_) => "over_socket",
        Dial::Ssh { .. } => "over_ssh",
        Dial::Linked { .. } => "over_link",
        Dial::Quic(_) => "over_quic",
        Dial::Ws(_) => "over_ws",
        #[cfg(feature = "iroh")]
        Dial::Iroh(_) => "over_iroh",
    }
}

/// One connection, before anything was said on it. It sends and brings whole
/// frames, and a call that is dropped loses none.
#[derive(Debug)]
pub struct Way {
    io: Io,
    name: String,
    waits: Waits,
    heard: VecDeque<Bytes>,
    /// How long the other side may take nothing.
    stall: Duration,
}

impl Way {
    /// Dial `target`, within so long, and [`Target::beside_old`] when nobody
    /// answers there. It starts no server there.
    ///
    /// # Errors
    ///
    /// [`WayError`].
    pub async fn dial(target: &Target, within: Duration) -> Result<Self, WayError> {
        let name = &target.name;
        // Boxed: an iroh dial is long.
        let made = Box::pin(async {
            phase("dial_started");
            let dial = plan(target).await?;
            phase(over(&dial));
            sign_in(&dial).await.map_err(|why| why.end(name))?;
            let made = establish_or_beside(&dial, target.beside_old().as_ref()).await;
            made.map_err(|why| why.end(name))
        });
        let made = tokio::time::timeout(within, made).await;
        let late = || {
            phase("dial_deadline");
            ConnectionEnd::Dropped(Some(timed_out(name, within)))
        };
        match made.unwrap_or_else(|_| Err(late())) {
            Ok(io) => {
                phase("dial_connected");
                Ok(Self::over(io, name.clone(), SEND_BUDGET))
            }
            Err(end) => Err(match diagnose(target, end).await {
                ConnectionEnd::Refused(why) => WayError::Refused(why),
                ConnectionEnd::Dropped(Some(why)) => WayError::broke(why),
                ConnectionEnd::Dropped(None) => WayError::broke(format!("{name} is not reached")),
            }),
        }
    }

    /// Over a socket of this machine, which may take its time.
    #[must_use]
    pub fn unix(stream: tokio::net::UnixStream) -> Self {
        Self::over(
            Io::from_unix_stream(stream),
            "the server".to_owned(),
            Duration::MAX,
        )
    }

    fn over(io: Io, name: String, stall: Duration) -> Self {
        Self {
            io,
            name,
            waits: Waits::default(),
            heard: VecDeque::new(),
            stall,
        }
    }

    /// The other side may take nothing for this long, and then it is over.
    pub const fn stalls_after(&mut self, stall: Duration) {
        self.stall = stall;
    }

    /// Put a frame behind those that wait to be sent.
    pub fn queue(&mut self, frame: Bytes) {
        self.waits.push(frame);
    }

    /// How many bytes wait to be sent.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.waits.bytes()
    }

    /// How much is here of a frame that is not all here, where one can tell.
    #[must_use]
    pub fn partial(&self) -> usize {
        self.io.partial()
    }

    /// Send all that waits.
    ///
    /// # Errors
    ///
    /// [`WayError`]. It is over then.
    pub async fn flush(&mut self) -> Result<(), WayError> {
        let written = self.io.write_waits(&mut self.waits, self.stall).await;
        written.map_err(|why| WayError::of(why, &self.name))
    }

    /// The next frame. `None`: the other side ended it.
    ///
    /// # Errors
    ///
    /// [`WayError`]. It is over then.
    pub async fn next(&mut self) -> Result<Option<Bytes>, WayError> {
        loop {
            while let Some(frame) = self.heard.pop_front() {
                // An empty one is a WebSocket's own sign of life.
                if !frame.is_empty() {
                    return Ok(Some(frame));
                }
            }
            let read = self.io.read_frames().await;
            match read.map_err(|why| WayError::of(why, &self.name))? {
                Some(frames) => self.heard.extend(frames),
                None => return Ok(None),
            }
        }
    }

    /// End it, and wait until the other side was told. One that is only
    /// dropped tells it nothing when its runtime goes at once.
    pub async fn shutdown(self) {
        self.io.shutdown().await;
    }

    /// This device has another network now. `false`: this way does not go
    /// along, or could not.
    pub fn moves(&mut self) -> bool {
        self.io.rebind(&self.name).unwrap_or(false)
    }

    /// The process at the other end, where the system tells.
    #[must_use]
    pub const fn peer_pid(&self) -> Option<i32> {
        self.io.peer_pid()
    }
}

impl Target {
    /// Where a 2.0 server can be reached while a 1.x server answers at this
    /// target, and for some minutes after that one ended. Only for a computer that
    /// is paired, whose certificate it must have too, and not through a relay.
    #[must_use]
    pub fn beside_old(&self) -> Option<Self> {
        let is_paired = self.cert_fingerprint.is_some() || self.authority.ca.is_some();
        if !is_paired || self.tls_server_name.is_some() {
            return None;
        }
        let transport = match &self.transport {
            Transport::Quic(authority) => Transport::Quic(further(authority)?),
            Transport::Ws(url) => {
                let mut url = url::Url::parse(url).ok()?;
                let port = url.port()?.checked_add(BESIDE_OLD)?;
                url.set_port(Some(port)).ok()?;
                Transport::Ws(url.into())
            }
            _ => return None,
        };
        Some(Self {
            transport,
            ..self.clone()
        })
    }
}

fn further(authority: &str) -> Option<String> {
    let (host, port) = authority.rsplit_once(':')?;
    let port = port.parse::<u16>().ok()?.checked_add(BESIDE_OLD)?;
    Some(format!("{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired(mut target: Target) -> Target {
        target.cert_fingerprint = Some("ab".repeat(32));
        target
    }

    #[test]
    fn it_is_two_ports_further_and_holds_to_the_same_certificate() -> Result<(), &'static str> {
        let far = paired(Target::quic("[fd7a::1]:8788"));
        let beside = far.beside_old().ok_or("none beside it")?;
        assert_eq!(
            beside.transport,
            Transport::Quic("[fd7a::1]:8790".to_owned())
        );
        assert_eq!(beside.cert_fingerprint, far.cert_fingerprint);
        let web = paired(Target::ws("wss://studio:8787")).beside_old();
        let web = web.ok_or("none beside it")?;
        assert_eq!(
            web.transport,
            Transport::Ws("wss://studio:8789/".to_owned())
        );
        Ok(())
    }

    #[test]
    fn nobody_looks_beside_what_is_not_paired_or_behind_a_relay() {
        assert_eq!(Target::quic("studio:8788").beside_old(), None);
        let mut relay = paired(Target::quic("relay:4433"));
        relay.tls_server_name = Some("studio".to_owned());
        assert_eq!(relay.beside_old(), None);
        assert_eq!(paired(Target::uds("/run/phux.sock")).beside_old(), None);
        assert_eq!(paired(Target::quic("studio:65535")).beside_old(), None);
    }
}

//! One-shot sessions.
//!
//! A verb's connection, negotiated once and never redialed. A [`Session`]
//! offers framed send/recv and an awaitable correlated request for every
//! request frame; it attaches to nothing on its own.
//!
//! The server may emit other frames before a reply and never re-sends them, so
//! the request methods return them inside [`Reply`].

use std::collections::VecDeque;

use bytes::Bytes;
use phux_protocol::ResourceKind;
use phux_protocol::caps::{BootstrapLimits, ClientCapabilities, Layer, LayerSet, ResourceKindSet};
use phux_protocol::wire::frame::{ErrorCode, FrameKind};
#[cfg(unix)]
use tokio::net::UnixStream;

use crate::connection::io::Io;
use crate::connection::{establish, establish_or_beside, sign_in};
use crate::dial::DIAL_TIMEOUT;
pub use crate::dial::{Dial, NoServer};
pub use crate::handshake::NegotiatedBootstrap;
use crate::handshake::{self, HelloOk, ServerInfo};

#[cfg(unix)]
mod beside;
mod error;
mod framed;
#[cfg(unix)]
mod relay;
mod reply;
mod requests;

pub use error::SessionError;
#[cfg(unix)]
pub use relay::Relayed;
pub use reply::{Answer, Refusal, Reply, unexpected_reply};

#[cfg(all(test, unix))]
use {crate::handshake::encode, phux_protocol::wire::framing};

/// The control-plane offer a verb negotiates by default: L3 metadata and
/// the default bootstrap profile.
///
/// Credential review is opt-in: generic verbs
/// and automation must not be able to approve an opaque credential request.
#[must_use]
pub const fn control_caps() -> ClientCapabilities {
    ClientCapabilities::new()
        .with_layers(LayerSet::with(&[Layer::L3]))
        .with_resource_kinds(ResourceKindSet::with(&[
            ResourceKind::Terminal,
            ResourceKind::AgentSession,
            ResourceKind::AccessibilityTree,
            ResourceKind::PixelSurface,
            ResourceKind::Document,
        ]))
}

/// A connection that attaches to nothing, never redials, and lives as long
/// as one verb. See the [module documentation](self).
#[derive(Debug)]
pub struct Session {
    link: Io,
    /// Complete control-stream frames read but not yet delivered.
    inbound: VecDeque<Bytes>,
    /// What `HELLO_OK` negotiated; `None` until [`Self::negotiate`].
    server: Option<ServerInfo>,
    next_attach_id: u32,
    /// A write found the server already gone.
    write_hit_closed_peer: bool,
}

// A verb borrows its session across awaits, and `phux-client`'s facade
// is held in `Send` futures, so the session stays `Send + Sync`.
const _: () = {
    const fn send_and_sync<T: Send + Sync>() {}
    send_and_sync::<Session>();
};

impl Session {
    /// Dial `dial` within [`DIAL_TIMEOUT`] and negotiate `HELLO` as
    /// `client_name` offering `client_caps`. On a plain QUIC link the offer
    /// adds per-Terminal streams (docs/protocol.md#quic-stream-routing).
    ///
    /// A development build refuses the production Unix socket
    /// (`phux_config_core::socket::refuse_dev_on_production`).
    ///
    /// # Errors
    ///
    /// Transport failures, a dial that outlasts its bound
    /// ([`SessionError::Unreachable`]), or the handshake errors of
    /// [`Self::negotiate`].
    pub async fn connect(
        dial: &Dial,
        client_name: String,
        client_caps: ClientCapabilities,
    ) -> Result<Self, SessionError> {
        let mut session = Self::dial(dial).await?;
        session.negotiate(client_name, client_caps).await?;
        Ok(session)
    }

    /// The transport half of [`Self::connect`]: dial `dial` within
    /// [`DIAL_TIMEOUT`], unnegotiated, so a caller can bound [`Self::negotiate`]
    /// on its own without changing how a dial failure is classified. An ssh
    /// sign-in, a person's time, comes before the bound.
    ///
    /// # Errors
    ///
    /// Transport failures, or a dial that outlasts its bound
    /// ([`SessionError::Unreachable`]).
    // Not an `async fn`: one more layer over an iroh dial's future takes
    // its callers' `Send` checks past the compiler's recursion limit.
    pub fn dial(dial: &Dial) -> impl Future<Output = Result<Self, SessionError>> + '_ {
        Self::dial_within(dial, DIAL_TIMEOUT)
    }

    /// [`Self::dial`], and `beside` when nobody answers there
    /// ([`crate::Target::beside_old`]).
    ///
    /// # Errors
    ///
    /// As [`Self::dial`], of `dial`.
    pub async fn dial_or_beside(
        dial: &Dial,
        beside: Option<&crate::Target>,
    ) -> Result<Self, SessionError> {
        refuse_production_socket(dial)?;
        sign_in(dial).await?;
        let made = establish_or_beside(dial, beside);
        let link = tokio::time::timeout(DIAL_TIMEOUT, made)
            .await
            .map_err(|_| dial_timed_out())??;
        Ok(Self::over(link))
    }

    /// [`Self::dial`] bounded by `bound`.
    pub(crate) async fn dial_within(
        dial: &Dial,
        bound: std::time::Duration,
    ) -> Result<Self, SessionError> {
        refuse_production_socket(dial)?;
        sign_in(dial).await?;
        let link = tokio::time::timeout(bound, establish(dial))
            .await
            .map_err(|_| dial_timed_out())??;
        Ok(Self::over(link))
    }

    /// Plan `target` under the registry's trust rules
    /// ([`crate::Target::plan`]), then [`Self::connect`] to it.
    ///
    /// # Errors
    ///
    /// A refused plan is [`SessionError::Connect`], a name that did not
    /// resolve [`SessionError::Unreachable`]; otherwise as
    /// [`Self::connect`].
    pub async fn connect_target(
        target: &crate::Target,
        client_name: String,
        client_caps: ClientCapabilities,
    ) -> Result<Self, SessionError> {
        let dial = tokio::time::timeout(DIAL_TIMEOUT, target.plan_dial())
            .await
            .map_err(|_| dial_timed_out())?
            .map_err(|error| match error {
                crate::dial::PlanError::Refused(message) => SessionError::Connect(message),
                crate::dial::PlanError::Unresolved(message) => SessionError::Unreachable(message),
            })?;
        // As 1.x clients expect.
        let dial = dial.without_a_server(NoServer::Start);
        Self::connect(&dial, client_name, client_caps).await
    }

    /// An unnegotiated session over an already-connected [`UnixStream`]:
    /// the in-process seam tests use for either end of a socket pair.
    #[must_use]
    #[cfg(unix)]
    pub fn from_stream(stream: UnixStream) -> Self {
        Self::over(Io::from_unix_stream(stream))
    }

    const fn over(link: Io) -> Self {
        Self {
            link,
            inbound: VecDeque::new(),
            server: None,
            next_attach_id: 1,
            write_hit_closed_peer: false,
        }
    }

    /// Negotiate the protocol once. [`Self::connect`] already did; this is
    /// for a `Self::from_stream` session on Unix.
    ///
    /// # Errors
    ///
    /// [`SessionError::IncompatibleProtocol`] when the server answers with
    /// `VERSION_INCOMPATIBLE`; [`SessionError::Refused`] for any other
    /// `ERROR`; [`SessionError::Protocol`] for a second negotiation, a
    /// `HELLO_OK` outside the offer, or any other reply.
    pub async fn negotiate(
        &mut self,
        client_name: String,
        client_caps: ClientCapabilities,
    ) -> Result<(), SessionError> {
        if self.server.is_some() {
            return Err(SessionError::Protocol(
                "HELLO negotiation already completed on this session".to_owned(),
            ));
        }
        self.send(&handshake::hello(client_name, client_caps))
            .await?;
        let answer = self.recv().await?;
        self.server = Some(accept_hello_reply(&client_caps, answer)?);
        Ok(())
    }

    /// Everything `HELLO_OK` negotiated; `None` before [`Self::negotiate`].
    #[must_use]
    pub const fn server(&self) -> Option<&ServerInfo> {
        self.server.as_ref()
    }

    /// What `HELLO_OK` selected; `None` before [`Self::negotiate`].
    #[must_use]
    pub fn negotiated_bootstrap(&self) -> Option<NegotiatedBootstrap> {
        self.server.as_ref().map(ServerInfo::bootstrap)
    }

    /// `HELLO_OK.server_id`, the server-incarnation id.
    #[must_use]
    pub fn server_id(&self) -> Option<&[u8]> {
        self.server.as_ref().map(|server| server.id.as_slice())
    }

    /// The server's pid, from the Unix socket's peer credentials (an OS
    /// fact, not a wire exchange). `None` on remote transports or when the
    /// platform omits it.
    #[must_use]
    pub const fn peer_pid(&self) -> Option<i32> {
        self.link.peer_pid()
    }

    /// Allocate a session-local, non-zero correlation id for an `ATTACH`.
    pub const fn next_attach_id(&mut self) -> u32 {
        let id = self.next_attach_id;
        self.next_attach_id = self.next_attach_id.wrapping_add(1);
        if self.next_attach_id == 0 {
            self.next_attach_id = 1;
        }
        id
    }

    /// Whether a write on this session failed because the server had
    /// already closed it (`BrokenPipe`, `ConnectionReset`,
    /// `ConnectionAborted`).
    ///
    /// Such a write is not why the session ended: the read side still holds
    /// whatever the server sent before it went (an explained exit, or the
    /// EOF a reconnect keys on), so a caller that sees this lets
    /// [`Self::recv`] name the ending instead of failing on the write.
    #[must_use]
    pub const fn write_hit_closed_peer(&self) -> bool {
        self.write_hit_closed_peer
    }

    /// Close cleanly: on QUIC send
    /// `CONNECTION_CLOSE` and wait until it is delivered, so the server
    /// reaps this consumer at once. Elsewhere dropping the link already is
    /// a clean close.
    pub async fn shutdown(self) {
        self.link.shutdown().await;
    }

    /// The decode bounds `HELLO_OK` selected, or the defaults before it.
    fn limits(&self) -> BootstrapLimits {
        self.server
            .as_ref()
            .map_or_else(BootstrapLimits::default, |server| server.limits)
    }
}

/// The negotiated [`ServerInfo`] from the server's answer to `HELLO`.
fn accept_hello_reply(
    offered: &ClientCapabilities,
    answer: FrameKind,
) -> Result<ServerInfo, SessionError> {
    match answer {
        FrameKind::HelloOk {
            protocol_major,
            protocol_minor,
            protocol_patch,
            server_caps,
            server_id,
            selected_profile,
            bootstrap_limits,
        } => HelloOk {
            protocol: (protocol_major, protocol_minor, protocol_patch),
            server_id,
            server_caps,
            profile: selected_profile,
            limits: bootstrap_limits,
        }
        .accept(offered)
        .map_err(|error| SessionError::Protocol(error.to_string())),
        FrameKind::Error { code, message, .. } => Err(hello_refusal(code, message)),
        _ => Err(SessionError::Protocol(unexpected_reply("HELLO"))),
    }
}

/// A production Unix socket is off limits to a development build.
fn refuse_production_socket(dial: &Dial) -> Result<(), SessionError> {
    let Dial::Uds(path) = dial else {
        return Ok(());
    };
    phux_config_core::socket::refuse_dev_on_production(path).map_err(|refusal| {
        SessionError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            refusal,
        ))
    })
}

/// `VERSION_INCOMPATIBLE` is a live server from another protocol major.
/// Every other `ERROR` on `HELLO` stays a plain refusal.
fn hello_refusal(code: ErrorCode, message: String) -> SessionError {
    if code == ErrorCode::VersionIncompatible {
        SessionError::IncompatibleProtocol(message)
    } else {
        SessionError::Refused(message)
    }
}

fn dial_timed_out() -> SessionError {
    SessionError::Unreachable(format!("no answer within {}s", DIAL_TIMEOUT.as_secs()))
}

#[cfg(test)]
#[cfg(unix)]
mod tests;

#[cfg(test)]
#[cfg(unix)]
mod newer_server_tests;

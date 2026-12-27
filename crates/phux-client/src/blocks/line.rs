//! A [`Line`]: what is said to a 2.0 server and back, and nothing kept of it.

use std::io;
use std::path::Path;
use std::time::Duration;

use bytes::BytesMut;
use phux_client_core::other_major::server_major;
use phux_client_runtime::connection::{Way, WayError, phase};
use phux_client_runtime::session::{Session, control_caps};
use phux_client_runtime::{Target, Transport};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{Detached, HelloOk, ToClient};
use phux_protocol::wire::frame::{DetachReason, ErrorCode};
use tokio::net::UnixStream;

use super::link::LinkError;

/// One connection that was greeted.
#[derive(Debug)]
pub(super) struct Line {
    pub(super) way: Way,
    pub(super) hello: HelloOk,
}

impl Line {
    /// Of the server on this socket.
    pub(super) async fn connect(socket: &Path, name: &str) -> Result<Self, LinkError> {
        Self::greet(local(socket).await?, name).await
    }

    /// Of the server on `computer`, which the one on this socket has linked.
    pub(super) async fn through(
        socket: &Path,
        computer: &str,
        name: &str,
    ) -> Result<Self, LinkError> {
        let mut way = local(socket).await?;
        let ask = ask::To {
            request_id: 1,
            computer: computer.to_owned(),
        };
        queue(&mut way, ask)?;
        match next(&mut way).await? {
            ToClient::Done(_) => Self::greet(way, name).await,
            ToClient::Failed(failed) => Err(LinkError::Refused(failed.into())),
            _ => Err(LinkError::Nonsense("no way".to_owned())),
        }
    }

    /// Of a computer this one is paired with.
    pub(super) async fn dial(
        target: &Target,
        name: &str,
        within: Duration,
    ) -> Result<Self, LinkError> {
        let way = Way::dial(target, within).await?;
        let greeted = tokio::time::timeout(within, Self::greet(way, name)).await;
        let late = |_| {
            phase("hello_deadline");
            LinkError::Silent(within)
        };
        match greeted.map_err(late)? {
            // It let this one in, and then it hung up on its first word.
            Err(LinkError::Io(_) | LinkError::Over(None)) if is_old(target, name, within).await => {
                phase("answered_old");
                Err(LinkError::Old)
            }
            greeted => greeted,
        }
    }

    async fn greet(mut way: Way, name: &str) -> Result<Self, LinkError> {
        queue(&mut way, ask::Hello::new(name))?;
        way.flush().await?;
        phase("hello_sent");
        let said = next(&mut way).await?;
        phase("hello_received");
        match said {
            ToClient::HelloOk(hello) => {
                phase("answered_two");
                phase("hello_accepted");
                Ok(Self { way, hello })
            }
            ToClient::Failed(no) if no.code == ErrorCode::VersionIncompatible => {
                if server_major(&no.message) > Some(wire::VERSION.major) {
                    return Err(LinkError::Newer);
                }
                phase("answered_old");
                Err(LinkError::Old)
            }
            ToClient::Failed(failed) => Err(LinkError::Refused(failed.into())),
            _ => Err(LinkError::Nonsense("no welcome".to_owned())),
        }
    }

    /// Put a message behind those that are still to be sent.
    pub(super) fn queue(&mut self, message: impl Into<FromClient>) -> Result<(), LinkError> {
        queue(&mut self.way, message)
    }

    /// The next message, once all that waits is sent. A call that is dropped
    /// loses nothing: the next one goes on from there.
    pub(super) async fn next(&mut self) -> Result<ToClient, LinkError> {
        next(&mut self.way).await
    }
}

/// Whether a 1.x server answers there. Over QUIC one hangs up before its
/// refusal of a 2.0 client is out, so it is asked in its own words. Nowhere
/// else: another way may ask the person to sign in once more.
async fn is_old(target: &Target, name: &str, within: Duration) -> bool {
    if !matches!(target.transport, Transport::Quic(_) | Transport::Iroh(_)) {
        return false;
    }
    let asks = Box::pin(async {
        let dial = target.plan().await.ok()?;
        let session = Session::connect(&dial, name.to_owned(), control_caps());
        session.await.ok()
    });
    matches!(tokio::time::timeout(within, asks).await, Ok(Some(_)))
}

async fn local(socket: &Path) -> Result<Way, LinkError> {
    phux_config::socket::refuse_dev_on_production(socket)
        .map_err(|why| io::Error::new(io::ErrorKind::PermissionDenied, why))?;
    phux_config::socket::refuse_shared_tmp(socket)?;
    Ok(Way::unix(UnixStream::connect(socket).await?))
}

fn queue(way: &mut Way, message: impl Into<FromClient>) -> Result<(), LinkError> {
    let mut out = BytesMut::new();
    let written = message.into().encode(&mut out);
    written.map_err(|why| LinkError::Nonsense(why.to_string()))?;
    way.queue(out.freeze());
    Ok(())
}

async fn next(way: &mut Way) -> Result<ToClient, LinkError> {
    // From here to the end nothing waits once a message is taken.
    way.flush().await?;
    let frame = way.next().await?.ok_or(LinkError::Over(None))?;
    let message = wire::FromServer::decode(&frame);
    let message = message.map_err(|why| LinkError::Nonsense(why.to_string()))?;
    match message {
        wire::FromServer::Client(ToClient::Detached(bye)) => Err(over(bye)),
        wire::FromServer::Client(message) => Ok(message),
        wire::FromServer::Creator(_) => Err(LinkError::Nonsense("that is for creators".to_owned())),
    }
}

fn over(bye: Detached) -> LinkError {
    let is = |reason: DetachReason| bye.reason == Some(reason as u8);
    match bye.message {
        _ if is(DetachReason::Requested) => LinkError::Dismissed,
        Some(why) if is(DetachReason::AuthenticationFailed) => LinkError::NotLetIn(why),
        why => LinkError::Over(why),
    }
}

impl From<WayError> for LinkError {
    fn from(why: WayError) -> Self {
        match why {
            WayError::Broke(why) => Self::Io(why),
            WayError::Nonsense(why) => Self::Nonsense(why),
            WayError::Refused(why) => Self::NotLetIn(why),
        }
    }
}

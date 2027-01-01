//! A computer that the server here has linked: the server is asked for it,
//! and the connection is one to that computer from then on.

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::FromServer;
use phux_protocol::v2::client::{FromClient, To};
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ErrorCode;

use super::establish::DialFailure;
use super::io::{Io, LinkError};
use crate::reconnect::is_fatal_refusal;

pub(super) async fn pass_on(mut io: Io, computer: &str) -> Result<Io, DialFailure> {
    let ask = To {
        request_id: 1,
        computer: computer.to_owned(),
    };
    let not_reached =
        |why: &str| DialFailure::Linked(format!("'{computer}' is not reached: {why}"));
    let mut frame = BytesMut::new();
    FromClient::from(ask)
        .encode(&mut frame)
        .map_err(|why| not_reached(&why.to_string()))?;
    if io.write_frame(&frame).await.is_err() {
        return Err(not_reached("the server here hung up"));
    }
    // Nothing comes after the answer until the client has said HELLO.
    let answer = match io.read_frames().await {
        Ok(Some(frames)) => frames.into_iter().next(),
        // Who may not be here any more often hears it only now, after the dial.
        Err(LinkError::Closed(why) | LinkError::Ws(why)) if is_fatal_refusal(&why) => {
            return Err(DialFailure::Remote(why));
        }
        Ok(None) | Err(_) => None,
    };
    let answer = answer.map(|frame| FromServer::decode(&frame));
    match answer {
        Some(Ok(FromServer::Client(ToClient::Done(_)))) => Ok(io),
        Some(Ok(FromServer::Client(ToClient::Failed(failed)))) => {
            Err(DialFailure::Linked(failed.message))
        }
        Some(Ok(FromServer::Client(ToClient::Detached(bye)))) => Err(not_reached(
            bye.message.as_deref().unwrap_or("the server here hung up"),
        )),
        _ => Err(not_reached("the server here passes no connections on")),
    }
}

/// The server here passed the client on to a linked computer, and finds out
/// only then that it can't get there.
pub(crate) fn unreached(frame: &Bytes) -> Option<String> {
    match FromServer::decode(frame) {
        Ok(FromServer::Client(ToClient::Failed(failed)))
            if failed.request_id.is_none() && failed.code == ErrorCode::SatelliteUnreachable =>
        {
            Some(failed.message)
        }
        _ => None,
    }
}

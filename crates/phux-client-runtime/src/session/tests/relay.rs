//! Another client's connection carried over a session's link.

use std::io;

use phux_protocol::v2::server::{Failed, ToClient};
use tokio::task::JoinHandle;

use super::*;
use crate::Target;
use crate::session::Relayed;

/// `relay` on its own task, with the client's end and the server's.
fn relayed() -> io::Result<(UnixStream, UnixStream, JoinHandle<Relayed>)> {
    let (link, server) = pair();
    let (near, client) = UnixStream::pair()?;
    let relay = tokio::task::spawn_local(link.relay(near, None));
    Ok((client, server, relay))
}

fn bytes_of(frames: impl IntoIterator<Item = FrameKind>) -> BytesMut {
    let mut bytes = BytesMut::new();
    for frame in frames {
        frame.encode(&mut bytes);
    }
    bytes
}

async fn ended(relay: JoinHandle<Relayed>) -> io::Result<Relayed> {
    Ok(tokio::time::timeout(WEDGE_TIMEOUT, relay).await??)
}

/// The client's last frames, a `DETACH` above all, must arrive though it
/// closes right behind them.
#[test]
fn frames_pass_both_ways_and_a_client_that_leaves_is_no_failure() -> io::Result<()> {
    block_on(async {
        let (mut client, mut server, relay) = relayed()?;
        let down = bytes_of((0..300).map(seq_ack));
        server.write_all(&down).await?;
        let got = read_frames(&mut client, down.len()).await;
        assert_eq!(got, (0..300).map(seq_ack).collect::<Vec<_>>());

        let up = bytes_of((0..3).map(seq_ack));
        client.write_all(&up).await?;
        drop(client);
        let got = read_frames(&mut server, up.len()).await;
        assert_eq!(got, (0..3).map(seq_ack).collect::<Vec<_>>());
        let end = ended(relay).await?;
        assert!(end.answered && end.failure.is_none(), "{end:?}");
        Ok(())
    })
}

/// A client that reconnects must first see everything the server said.
#[test]
fn a_lost_link_closes_the_client_after_the_last_frame() -> io::Result<()> {
    block_on(async {
        let (mut client, mut server, relay) = relayed()?;
        let last = bytes_of([seq_ack(9)]);
        server.write_all(&last).await?;
        drop(server);
        assert_eq!(read_frames(&mut client, last.len()).await, [seq_ack(9)]);
        assert_eq!(client.read(&mut [0; 1]).await?, 0);
        let end = ended(relay).await?;
        assert!(
            end.answered && matches!(end.failure, Some(SessionError::Disconnected)),
            "{end:?}"
        );
        Ok(())
    })
}

/// Both sides write more than their sockets hold before either reads.
#[test]
fn a_flood_against_a_large_paste_does_not_stand_still() -> io::Result<()> {
    const EACH: u64 = 200_000;
    block_on(async {
        let (client, server, relay) = relayed()?;
        let flood = bytes_of((0..EACH).map(seq_ack));
        let size = flood.len();
        let pour = |mut from: UnixStream, bytes: BytesMut| async move {
            from.write_all(&bytes).await?;
            io::Result::Ok(read_frames(&mut from, size).await.len())
        };
        let server = tokio::task::spawn_local(async move {
            let (mut read, mut write) = server.into_split();
            let writing = tokio::task::spawn_local(async move {
                write.write_all(&bytes_of((0..EACH).map(seq_ack))).await
            });
            let mut taken = vec![0; size];
            read.read_exact(&mut taken).await?;
            writing.await?
        });
        let took = tokio::time::timeout(WEDGE_TIMEOUT, pour(client, flood)).await??;
        assert_eq!(took as u64, EACH);
        server.await??;
        ended(relay).await?;
        Ok(())
    })
}

/// The server here passed it on, and could not get there.
fn unreached() -> Result<BytesMut, Box<dyn std::error::Error>> {
    let failed = Failed {
        request_id: None,
        code: ErrorCode::SatelliteUnreachable,
        message: "no phux there".to_owned(),
        refusal: None,
        outcome: None,
        operation: None,
    };
    let mut frame = BytesMut::new();
    ToClient::from(failed).encode(&mut frame)?;
    Ok(frame)
}

/// To the client it is a connection that broke, which it opens again.
#[test]
fn a_linked_computer_that_is_not_reached_is_no_answer() -> Result<(), Box<dyn std::error::Error>> {
    block_on(async {
        let (mut client, mut server, relay) = relayed()?;
        server.write_all(&unreached()?).await?;
        assert_eq!(client.read(&mut [0; 1]).await?, 0);
        let end = ended(relay).await?;
        let why = end.failure;
        assert!(
            !end.answered
                && matches!(&why, Some(SessionError::Unreachable(why)) if why == "no phux there"),
            "{why:?}"
        );
        Ok(())
    })
}

/// Whoever shares the client's connection can tell it why.
#[test]
fn a_client_can_still_be_told_after_it() -> io::Result<()> {
    block_on(async {
        let (link, server) = pair();
        let (near, mut client) = UnixStream::pair()?;
        let near = near.into_std()?;
        let mut last = UnixStream::from_std(near.try_clone()?)?;
        let relay = tokio::task::spawn_local(link.relay(UnixStream::from_std(near)?, None));
        drop(server);
        ended(relay).await?;
        last.write_all(b"why").await?;
        drop(last);
        let mut said = String::new();
        client.read_to_string(&mut said).await?;
        assert_eq!(said, "why");
        Ok(())
    })
}

/// What `unheard_refusal` makes of a server that answers a 1.x client so.
fn unheard(
    answer: impl FnOnce(&ClientCapabilities) -> Option<BytesMut> + 'static,
) -> io::Result<Option<Bytes>> {
    block_on(async {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("s");
        let listener = tokio::net::UnixListener::bind(&path)?;
        let target = Target::uds(&path);
        let served = async {
            let (mut server, _) = listener.accept().await?;
            let mut hello = BytesMut::new();
            let offer = loop {
                server.read_buf(&mut hello).await?;
                if let Ok((FrameKind::Hello { client_caps, .. }, _)) = FrameKind::decode(&hello) {
                    break client_caps;
                }
            };
            if let Some(frames) = answer(&offer) {
                server.write_all(&frames).await?;
            }
            Ok::<_, io::Error>(())
        };
        let (served, unheard) = tokio::join!(served, target.unheard_refusal());
        served.map(|()| unheard)
    })
}

#[test]
fn a_server_that_takes_a_1x_client_is_old() -> io::Result<()> {
    let caps = phux_protocol::caps::ServerCapabilities::new();
    let refusal = unheard(move |offer| Some(bytes_of([hello_ok(offer, caps)])))?;
    let said = refusal.map(|frame| phux_protocol::v2::FromServer::decode(&frame));
    let Some(Ok(phux_protocol::v2::FromServer::Client(ToClient::Failed(no)))) = said else {
        panic!("{said:?}")
    };
    assert_eq!(no.code, ErrorCode::VersionIncompatible);
    assert!(no.message.contains("server requires 1.x"), "{}", no.message);
    Ok(())
}

/// Nobody is told to update a computer that restarts, is away, or runs 2.0.
#[test]
fn a_server_that_is_lost_or_new_is_not_old() -> io::Result<()> {
    assert_eq!(unheard(|_| None)?, None);
    let new = unheard(|_| {
        let mut said = BytesMut::new();
        let offered = phux_protocol::Version {
            major: 1,
            minor: 0,
            patch: 0,
        };
        phux_protocol::v2::refuse_version(offered, &mut said).ok()?;
        Some(said)
    })?;
    assert_eq!(new, None);
    let gone = Target::uds("/nonexistent/phux.sock");
    assert_eq!(block_on(gone.unheard_refusal()), None);
    Ok(())
}

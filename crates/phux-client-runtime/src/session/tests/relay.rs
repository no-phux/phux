//! Another client's connection carried over a session's link.

use std::io;

use tokio::task::JoinHandle;

use super::*;
use crate::session::Relayed;

/// `relay` on its own task, with the client's end and the server's.
fn relayed() -> io::Result<(UnixStream, UnixStream, JoinHandle<Relayed>)> {
    let (link, server) = pair();
    let (near, client) = UnixStream::pair()?;
    let relay = tokio::task::spawn_local(link.relay(near));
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

//! QUIC transport tests: Terminal stream provenance and the multiplexer.

use super::*;

/// A loopback connection whose control stream already carried [`FRAME`].
struct Connected {
    _dir: tempfile::TempDir,
    _listener: QuicListener,
    _endpoint: quinn::Endpoint,
    conn: quinn::Connection,
    control: quinn::SendStream,
    control_recv: quinn::RecvStream,
    reader: QuicMuxReader,
    writer: QuicWriter,
}

async fn connected(endpoint: quinn::Endpoint) -> Connected {
    let (dir, listener, addr) = listener(None);
    let client = async {
        let (conn, mut send, recv) = open_control(&endpoint, addr).await;
        send.write_all(&FRAME).await.unwrap();
        (conn, send, recv)
    };
    let (accepted, (conn, control, control_recv)) = join_bounded(listener.accept(), client).await;
    let (reader, writer, _) = accepted.unwrap();
    Connected {
        _dir: dir,
        _listener: listener,
        _endpoint: endpoint,
        conn,
        control,
        control_recv,
        reader,
        writer,
    }
}

impl Connected {
    /// Open a Terminal stream and send its `STREAM_BIND`.
    async fn bind(&self, terminal: u32) -> (quinn::SendStream, quinn::RecvStream) {
        let (mut send, recv) = self.conn.open_bi().await.unwrap();
        send.write_all(&stream_bind_bytes(terminal, 1))
            .await
            .unwrap();
        (send, recv)
    }

    async fn read_frame(&mut self) -> BytesMut {
        tokio::time::timeout(Duration::from_secs(5), self.reader.read_frame())
            .await
            .expect("frame arrives")
            .unwrap()
            .unwrap()
    }

    /// The next lifecycle event; a frame in the meantime is a failure.
    async fn next_event_not_frame(
        &mut self,
        events: &mut tokio::sync::mpsc::Receiver<QuicStreamEvent>,
    ) -> QuicStreamEvent {
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                event = events.recv() => event.expect("event channel open"),
                frame = self.reader.read_frame() => panic!("unexpected frame: {frame:?}"),
            }
        })
        .await
        .expect("event arrives")
    }
}

async fn next_event(events: &mut tokio::sync::mpsc::Receiver<QuicStreamEvent>) -> QuicStreamEvent {
    tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("event arrives")
        .expect("event channel open")
}

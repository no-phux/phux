//! Negotiated frame compression (`docs/protocol.md#framing`): an attach that
//! offers DEFLATE decodes the same bootstrap as one that offers nothing, for
//! a fraction of the wire bytes.

#![allow(
    clippy::print_stderr,
    clippy::cast_precision_loss,
    reason = "prints the measured ratio"
)]

use std::time::Duration;

use phux_protocol::caps::{ClientCapabilities, Compression, CompressionSet, LayerSet};
use phux_protocol::wire::frame::{AttachTarget, FrameKind};
use phux_server::LaunchCommand as CommandBuilder;
use tempfile::TempDir;
use tokio::net::UnixStream;

use phux_server_testkit::{
    SOCKET_CONNECT_DEADLINE, recv_framed, run_local, send_frame, spawn_server_with_seed_cmd,
    wait_for_raw_socket,
};

use super::common::attach;

/// A pane wide and tall enough that libghostty's capture emits a real page.
const COLS: u16 = 200;
const ROWS: u16 = 50;

/// What one attach put on the wire and what it decoded to.
struct AttachTrace {
    /// Bytes read off the socket from `ATTACH` to `BOOTSTRAP_READY`, inclusive
    /// of every frame header — the number a remote link actually pays.
    wire_bytes: usize,
    /// Concatenated `BOOTSTRAP_CHUNK` payloads, in order.
    prefix: Vec<u8>,
    /// Whether any frame arrived inside a `FRAME_COMPRESSED` envelope.
    saw_envelope: bool,
}

async fn hello(stream: &mut UnixStream, compression: CompressionSet) -> Compression {
    send_frame(
        stream,
        &phux_server_testkit::hello(
            "compression-gate",
            ClientCapabilities::new()
                .with_layers(LayerSet::all())
                .with_compression(compression),
        ),
    )
    .await;
    let framed = recv_framed(stream).await;
    match FrameKind::decode(&framed).expect("HELLO_OK decodes").0 {
        FrameKind::HelloOk { server_caps, .. } => server_caps.compression,
        other => panic!("expected HELLO_OK, got {other:?}"),
    }
}

/// Attach and read to `BOOTSTRAP_READY`, accounting every byte.
async fn trace_attach(stream: &mut UnixStream) -> AttachTrace {
    let target = AttachTarget::ByName("bench".to_owned());
    trace(stream, attach(target, COLS, ROWS)).await
}

async fn trace(stream: &mut UnixStream, attach: FrameKind) -> AttachTrace {
    send_frame(stream, &attach).await;

    let mut trace = AttachTrace {
        wire_bytes: 0,
        prefix: Vec::new(),
        saw_envelope: false,
    };
    for _ in 0..512 {
        let framed = recv_framed(stream).await;
        trace.wire_bytes += framed.len();
        // `decode` hides the envelope; only the wire type byte shows it.
        if framed[4] == phux_protocol::wire::frame::TYPE_FRAME_COMPRESSED {
            trace.saw_envelope = true;
        }
        let (frame, _) = FrameKind::decode(&framed).expect("frame decodes");
        match frame {
            FrameKind::BootstrapChunk { payload, .. } => trace.prefix.extend_from_slice(&payload),
            FrameKind::BootstrapReady { .. } => return trace,
            _ => {}
        }
    }
    panic!("never reached BOOTSTRAP_READY");
}

/// The gate. A client that offers DEFLATE gets a byte-identical bootstrap
/// prefix for a fraction of the wire bytes; a client that offers nothing gets
/// exactly the bytes it always got.
#[test]
fn compression_shrinks_the_bootstrap_without_changing_it() {
    let dir = TempDir::new().expect("tempdir");
    let socket = dir.path().join("phux.sock");
    let mut cmd = CommandBuilder::new("/bin/sh");
    // Lines with text: the empty end of a row takes no bytes worth shrinking.
    cmd.args([
        "-c",
        "sleep 0.4; seq 1 400 | sed 's/$/ of the lines that a program printed in this pane, wide enough that fifty of them on the screen are worth a compressed frame/'; sleep 60",
    ]);

    run_local(async move {
        let (shutdown, handle) = spawn_server_with_seed_cmd(socket.clone(), "bench", cmd);

        // A discarded warm-up attach resizes the seed pane to 200x50.
        {
            let mut warmup = wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await;
            hello(&mut warmup, CompressionSet::new()).await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            let _ = trace_attach(&mut warmup).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;

        let mut plain_stream = wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await;
        assert_eq!(
            hello(&mut plain_stream, CompressionSet::new()).await,
            Compression::None,
            "a client that offers nothing must be told nothing was selected",
        );
        let plain = trace_attach(&mut plain_stream).await;

        let mut deflate_stream = wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await;
        assert_eq!(
            hello(&mut deflate_stream, CompressionSet::all()).await,
            Compression::Deflate,
            "an offer of DEFLATE must come back selected",
        );
        let deflated = trace_attach(&mut deflate_stream).await;

        assert!(
            !plain.saw_envelope,
            "a client that offered nothing must never receive an envelope",
        );
        assert!(
            deflated.saw_envelope,
            "a {}-byte bootstrap must have been worth wrapping",
            plain.wire_bytes,
        );
        assert_eq!(
            deflated.prefix, plain.prefix,
            "the engine's opaque bytes must survive the transform exactly \
             (docs/protocol.md#handshake)",
        );
        assert!(
            !plain.prefix.is_empty(),
            "the fixture must produce a real native prefix",
        );
        assert!(
            deflated.wire_bytes * 3 < plain.wire_bytes,
            "expected a large reduction on the wire, got {} from {}",
            deflated.wire_bytes,
            plain.wire_bytes,
        );
        eprintln!(
            "first-paint wire bytes: plain={} deflated={} ({:.1}x), prefix={} bytes",
            plain.wire_bytes,
            deflated.wire_bytes,
            plain.wire_bytes as f64 / deflated.wire_bytes as f64,
            plain.prefix.len(),
        );

        drop(plain_stream);
        drop(deflate_stream);
        let _ = shutdown.send(());
        let _ = handle.await;
    });
}

/// Numbered lines and blank ones, most of them scrolled off: a client that
/// asks for history has every line, in order.
#[test]
fn an_attach_with_history_carries_every_line() {
    let dir = TempDir::new().expect("tempdir");
    let socket = dir.path().join("phux.sock");
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", "seq 1 400 | sed 's/.*/line &./;G'; sleep 60"]);

    run_local(async move {
        let (shutdown, handle) = spawn_server_with_seed_cmd(socket.clone(), "bench", cmd);
        let target = AttachTarget::ByName("bench".to_owned());
        let deadline = tokio::time::Instant::now() + SOCKET_CONNECT_DEADLINE;
        let text = loop {
            let mut stream = wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await;
            hello(&mut stream, CompressionSet::new()).await;
            let mut request = attach(target.clone(), COLS, ROWS);
            if let FrameKind::Attach {
                request_scrollback,
                scrollback_limit_lines,
                ..
            } = &mut request
            {
                *request_scrollback = true;
                *scrollback_limit_lines = 50_000;
            }
            let prefix = trace(&mut stream, request).await.prefix;
            let text = String::from_utf8_lossy(&prefix).into_owned();
            if text.contains("line 400.") {
                break text;
            }
            assert!(tokio::time::Instant::now() < deadline, "no last line");
        };
        let numbers: Vec<u32> = text
            .split("line ")
            .skip(1)
            .filter_map(|rest| rest.split_once('.')?.0.parse().ok())
            .collect();
        assert_eq!(numbers, (1..=400).collect::<Vec<_>>());

        let _ = shutdown.send(());
        let _ = handle.await;
    });
}

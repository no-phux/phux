//! The test's own end of the server's socket, frame by frame, and the waits
//! that such tests share.

use std::future::Future;
use std::path::Path;
use std::time::{Duration, Instant};

use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::caps::{ClientCapabilities, ColorSupport, LayerSet};
use phux_protocol::ids::{GroupId, ResourceId};
use phux_protocol::wire::frame::{FrameKind, SpawnResult};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;

/// How long a frame may take. Generous, because these tests run beside many
/// others: only a server that hangs takes so long.
pub const WIRE_RECV_TIMEOUT: Duration = Duration::from_secs(15);

/// Runs `test` on a runtime of its own, with a `LocalSet`.
///
/// # Panics
///
/// When there can be no runtime.
pub fn run_local(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, test);
}

/// Asks `observe` every `poll` until it has something.
///
/// # Panics
///
/// When it has nothing within `deadline`; the message names `what`.
pub async fn eventually<T>(
    what: &str,
    deadline: Duration,
    poll: Duration,
    mut observe: impl FnMut() -> Option<T>,
) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = observe() {
            return found;
        }
        let waited = start.elapsed();
        assert!(
            waited < deadline,
            "timed out after {deadline:?} waiting for {what}"
        );
        tokio::time::sleep(poll).await;
    }
}

/// Connects to `socket` and says `HELLO`.
///
/// # Panics
///
/// When nobody answers with `HELLO_OK`.
pub async fn connect(socket: &Path) -> UnixStream {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let hello = FrameKind::Hello {
        client_name: "phux-old-server".to_owned(),
        protocol_major: PROTOCOL_VERSION.major,
        protocol_minor: PROTOCOL_VERSION.minor,
        protocol_patch: PROTOCOL_VERSION.patch,
        client_caps: ClientCapabilities::new()
            .with_color_support(ColorSupport::TrueColor)
            .with_layers(LayerSet::all()),
    };
    send_frame(&mut stream, &hello).await;
    let answer = recv(&mut stream).await;
    assert!(matches!(answer, FrameKind::HelloOk { .. }), "{answer:?}");
    stream
}

/// Sends one frame.
///
/// # Panics
///
/// When the server has gone.
pub async fn send_frame(stream: &mut UnixStream, frame: &FrameKind) {
    let mut bytes = bytes::BytesMut::new();
    frame.encode(&mut bytes);
    stream.write_all(&bytes).await.unwrap();
}

/// One frame as it came, its length first.
///
/// # Panics
///
/// When the server has gone.
pub async fn recv_framed(stream: &mut UnixStream) -> Vec<u8> {
    let mut framed = vec![0; 4];
    stream.read_exact(&mut framed).await.unwrap();
    let length = u32::from_be_bytes([framed[0], framed[1], framed[2], framed[3]]);
    framed.resize(4 + usize::try_from(length).unwrap(), 0);
    stream.read_exact(&mut framed[4..]).await.unwrap();
    framed
}

/// The next frame.
///
/// # Panics
///
/// When none comes within [`WIRE_RECV_TIMEOUT`].
pub async fn recv(stream: &mut UnixStream) -> FrameKind {
    let framed = tokio::time::timeout(WIRE_RECV_TIMEOUT, recv_framed(stream));
    let framed = framed.await.expect("no frame in time");
    FrameKind::decode(&framed).unwrap().0
}

/// The first thing that `wanted` finds in the frames that come.
pub async fn recv_until<T>(
    stream: &mut UnixStream,
    mut wanted: impl FnMut(FrameKind) -> Option<T>,
) -> T {
    loop {
        if let Some(found) = wanted(recv(stream).await) {
            return found;
        }
    }
}

/// Asks for a pane in the first session that runs `argv` in `size`.
#[must_use]
pub fn spawn(request_id: u32, argv: &[&str], size: Option<(u16, u16)>) -> FrameKind {
    FrameKind::SpawnResource {
        request_id,
        group: GroupId::new(1),
        command: Some(argv.iter().map(|&word| word.to_owned()).collect()),
        cwd: None,
        env: None,
        term: None,
        satellite: None,
        owner_terminal: None,
        agent_session: None,
        initial_size: size,
        resource: None,
    }
}

/// The pane that the answer to [`spawn`] names, if `frame` is that answer.
///
/// # Panics
///
/// When it was refused.
#[must_use]
pub fn spawned(frame: FrameKind, request_id: u32) -> Option<ResourceId> {
    match frame {
        FrameKind::ResourceSpawned {
            request_id: id,
            result,
        } if id == request_id => match result {
            SpawnResult::Ok(terminal) => Some(terminal),
            refused => panic!("the spawn failed: {refused:?}"),
        },
        _ => None,
    }
}

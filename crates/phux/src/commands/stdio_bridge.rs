//! `phux stdio-bridge` — splice stdin/stdout to the local server socket: the
//! remote end of the SSH-stdio transport, run as
//! `ssh HOST phux stdio-bridge`.
//!
//! Byte-transparent except for the opening HELLO, which it stamps with the
//! `SSH_CONNECTION` endpoints as `ssh_origin` (always replacing the client's
//! own), so the server reports the connection as `ssh-stdio`
//! (`docs/remote.md#who-can-do-what`). The stamp is a label, not a verified fact, and
//! grants nothing. Trust comes from the UDS's owner-only permissions; ssh
//! supplies authentication, so no bearer preamble is consumed. stdout carries
//! protocol bytes only.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use phux_config::socket::default_socket_path;
use phux_protocol::wire::LENGTH_PREFIX_LEN;
use phux_protocol::wire::frame::{MAX_PRE_HELLO_FRAME_LEN, TYPE_PING};
use phux_protocol::wire::framing::decode_length_bounded;
use phux_protocol::wire::ssh_origin::{SshOrigin, restamp_hello};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// Idle reads are unlimited. A wedged peer must not keep the bridge alive
// forever after its SSH/WSL launcher closes while a write is backpressured.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a server that takes nothing more may go on saying why.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// Run the bridge until either side closes: exit 0 on a clean close, 1 when
/// the socket cannot be connected or the splice fails.
pub(crate) fn run_stdio_bridge(socket: Option<PathBuf>) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    if let Err(refusal) = phux_config::socket::refuse_dev_on_production(&socket_path) {
        error!("stdio-bridge: {refusal}");
        return ExitCode::FAILURE;
    }
    if let Err(refusal) = phux_config::socket::refuse_shared_tmp(&socket_path) {
        error!("stdio-bridge: {refusal}");
        return ExitCode::FAILURE;
    }
    let origin = ssh_origin_from_env(
        std::env::var("SSH_CONNECTION").ok().as_deref(),
        std::env::var("SSH_CLIENT").ok().as_deref(),
    );
    let runtime = match crate::commands::cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let code = runtime.block_on(async move {
        let stream = match tokio::net::UnixStream::connect(&socket_path).await {
            Ok(stream) => stream,
            Err(err) => {
                error!(
                    "stdio-bridge: cannot connect to server socket {}: {err}",
                    socket_path.display()
                );
                return ExitCode::FAILURE;
            }
        };
        bridge(stream, origin).await
    });
    // A plain runtime drop would wait on the blocking-pool stdin read until
    // the peer typed again; abandon it instead.
    runtime.shutdown_background();
    code
}

/// The ssh endpoints from `SSH_CONNECTION`, or the older `SSH_CLIENT` (no
/// server address). `None` outside ssh or when neither parses.
fn ssh_origin_from_env(connection: Option<&str>, client: Option<&str>) -> Option<SshOrigin> {
    connection
        .and_then(parse_ssh_connection)
        .or_else(|| client.and_then(parse_ssh_client))
}

fn parse_ssh_connection(value: &str) -> Option<SshOrigin> {
    let fields: Vec<&str> = value.split_whitespace().collect();
    let [client_ip, client_port, server_ip, server_port] = fields.as_slice() else {
        return None;
    };
    Some(SshOrigin {
        client: endpoint(client_ip, client_port)?,
        server: endpoint(server_ip, server_port),
    })
}

fn parse_ssh_client(value: &str) -> Option<SshOrigin> {
    let fields: Vec<&str> = value.split_whitespace().collect();
    let [client_ip, client_port, _server_port] = fields.as_slice() else {
        return None;
    };
    Some(SshOrigin {
        client: endpoint(client_ip, client_port)?,
        server: None,
    })
}

fn endpoint(ip: &str, port: &str) -> Option<SocketAddr> {
    // A link-local IPv6 address can carry a `%zone` suffix, which `IpAddr`
    // does not parse and the server has no use for.
    let ip: IpAddr = ip.split('%').next()?.parse().ok()?;
    Some(SocketAddr::new(ip, port.parse().ok()?))
}

/// Splice both ways until one direction finishes. Client-to-server first
/// goes through [`forward_hello`]; server-to-client runs from the start so a
/// `PONG` is never held back. A server that stopped reading may still have said
/// why it refuses this client, so that is read to its end; otherwise the other
/// direction is dropped, not drained. The dialer owns reconnection.
async fn bridge(stream: tokio::net::UnixStream, origin: Option<SshOrigin>) -> ExitCode {
    let mut stdout = tokio::io::stdout();
    let result = splice(tokio::io::stdin(), &mut stdout, stream, origin).await;
    // Flush what the winning (or losing) copy already buffered toward
    // the remote peer before exiting; stdout may be a pipe with bytes
    // in flight.
    let result = match result {
        Ok(copied) => flush_with_deadline(&mut stdout, WRITE_TIMEOUT)
            .await
            .map(|()| copied),
        Err(error) => Err(error),
    };
    match result {
        Ok(_) => ExitCode::SUCCESS,
        // A closed stdout is the normal end (the ssh client hung up), so it exits
        // 0 like stdin EOF.
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(err) => {
            error!("stdio-bridge: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn splice<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    mut input: R,
    output: &mut W,
    stream: tokio::net::UnixStream,
    origin: Option<SshOrigin>,
) -> io::Result<u64> {
    let (mut from_server, mut to_server) = stream.into_split();
    let inbound = async {
        forward_hello(&mut input, &mut to_server, origin).await?;
        copy_with_write_deadline(&mut input, &mut to_server, WRITE_TIMEOUT).await
    };
    let mut outbound = std::pin::pin!(copy_with_write_deadline(
        &mut from_server,
        output,
        WRITE_TIMEOUT
    ));
    tokio::select! {
        inbound = inbound => {
            if inbound.is_err() {
                let _ = tokio::time::timeout(LAST_WORDS, outbound).await;
            }
            inbound
        }
        outbound = &mut outbound => outbound,
    }
}

async fn write_with_deadline<W: AsyncWrite + Unpin>(
    output: &mut W,
    bytes: &[u8],
    timeout: Duration,
) -> io::Result<()> {
    tokio::time::timeout(timeout, output.write_all(bytes))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "stdio bridge write stalled"))?
}

async fn flush_with_deadline<W: AsyncWrite + Unpin>(
    output: &mut W,
    timeout: Duration,
) -> io::Result<()> {
    tokio::time::timeout(timeout, output.flush())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "stdio bridge flush stalled"))?
}

/// Do not time out a quiet shell; only a write with no completion is bounded.
async fn copy_with_write_deadline<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    input: &mut R,
    output: &mut W,
    timeout: Duration,
) -> io::Result<u64> {
    let mut buffer = vec![0; 32 * 1024].into_boxed_slice();
    let mut copied = 0;
    loop {
        let count = input.read(&mut buffer).await?;
        if count == 0 {
            flush_with_deadline(output, timeout).await?;
            return Ok(copied);
        }
        write_with_deadline(output, &buffer[..count], timeout).await?;
        // Tokio stdout accepts writes into a blocking-worker buffer. Bound
        // completion before returning to an unlimited idle read.
        flush_with_deadline(output, timeout).await?;
        copied += count as u64;
    }
}

/// Forward the client's opening frames, stamping its HELLO: each pre-HELLO
/// `PING` passes unchanged, the first other frame goes through
/// [`restamp_hello`] (leaving with exactly the bridge's `ssh_origin` or none),
/// and anything invalid is forwarded for the server to refuse.
async fn forward_hello<R, W>(
    input: &mut R,
    output: &mut W,
    origin: Option<SshOrigin>,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    loop {
        let frame = match read_opening_frame(input).await? {
            Opening::Closed => return Ok(()),
            Opening::Unframed(bytes) => {
                return write_with_deadline(output, &bytes, WRITE_TIMEOUT).await;
            }
            Opening::Frame(frame) => frame,
        };
        if frame.get(LENGTH_PREFIX_LEN) == Some(&TYPE_PING) {
            write_with_deadline(output, &frame, WRITE_TIMEOUT).await?;
            continue;
        }
        let stamped = restamp_hello(&frame, origin);
        return write_with_deadline(output, stamped.as_deref().unwrap_or(&frame), WRITE_TIMEOUT)
            .await;
    }
}

/// One read from the client before HELLO.
enum Opening {
    /// A whole frame: length prefix, type byte, and body.
    Frame(Vec<u8>),
    /// A header whose length framing forbids, to pass through as-is.
    Unframed(Vec<u8>),
    /// The client closed its side before a whole frame arrived.
    Closed,
}

async fn read_opening_frame<R>(input: &mut R) -> io::Result<Opening>
where
    R: AsyncRead + Unpin,
{
    let mut header = [0u8; LENGTH_PREFIX_LEN];
    if !read_fully(input, &mut header).await? {
        return Ok(Opening::Closed);
    }
    let Ok(body_len) = decode_length_bounded(header, MAX_PRE_HELLO_FRAME_LEN) else {
        return Ok(Opening::Unframed(header.to_vec()));
    };
    let mut frame = vec![0u8; LENGTH_PREFIX_LEN + body_len];
    let (prefix, body) = frame.split_at_mut(LENGTH_PREFIX_LEN);
    prefix.copy_from_slice(&header);
    if !read_fully(input, body).await? {
        return Ok(Opening::Closed);
    }
    Ok(Opening::Frame(frame))
}

/// `read_exact`, reporting end of input before `buf` fills as `false`.
async fn read_fully<R>(input: &mut R, buf: &mut [u8]) -> io::Result<bool>
where
    R: AsyncRead + Unpin,
{
    match input.read_exact(buf).await {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
#[path = "stdio_bridge_flush_tests.rs"]
mod flush_tests;

#[cfg(test)]
mod tests {

    use bytes::BytesMut;
    use phux_protocol::caps::ClientCapabilities;
    use phux_protocol::wire::decode::Decoder;
    use phux_protocol::wire::frame::{FrameKind, MAX_PRE_HELLO_FRAME_LEN};
    use phux_protocol::wire::ssh_origin::SshOrigin;

    use super::{forward_hello, ssh_origin_from_env};

    #[tokio::test]
    async fn a_backpressured_bridge_write_has_a_deadline() {
        let mut input: &[u8] = &[7; 4096];
        let (mut writer, _unread_peer) = tokio::io::duplex(1);
        let error = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            super::copy_with_write_deadline(
                &mut input,
                &mut writer,
                std::time::Duration::from_millis(10),
            ),
        )
        .await
        .expect("teardown bound")
        .expect_err("write cannot finish");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn the_write_deadline_does_not_disconnect_an_idle_bridge() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let (mut input, mut source) = tokio::io::duplex(32);
        let (mut output, mut destination) = tokio::io::duplex(32);
        let copy = tokio::spawn(async move {
            super::copy_with_write_deadline(
                &mut input,
                &mut output,
                std::time::Duration::from_millis(10),
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(!copy.is_finished(), "an idle read must not expire");
        source.write_all(b"hello").await.unwrap();
        source.shutdown().await.unwrap();
        assert_eq!(copy.await.unwrap().unwrap(), 5);
        let mut bytes = Vec::new();
        destination.read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes, b"hello");
    }

    /// A server that refuses the HELLO closes before it read what the client
    /// sent next, and writing that fails. Its answer still arrives.
    #[tokio::test]
    async fn a_refusal_arrives_when_the_server_stopped_reading() -> std::io::Result<()> {
        use tokio::io::AsyncWriteExt as _;

        let (stream, mut server) = tokio::net::UnixStream::pair()?;
        server.write_all(b"why it refuses").await?;
        drop(server);
        let hello = hello(ClientCapabilities::new());
        let mut output = Vec::new();
        let ended = super::splice(&hello[..], &mut output, stream, None).await;
        assert_eq!(output, b"why it refuses", "{ended:?}");
        Ok(())
    }

    fn origin(client: &str, server: Option<&str>) -> SshOrigin {
        SshOrigin {
            client: client.parse().expect("client endpoint"),
            server: server.map(|server| server.parse().expect("server endpoint")),
        }
    }

    fn encoded(frame: &FrameKind) -> Vec<u8> {
        let mut buf = BytesMut::new();
        frame.encode(&mut buf);
        buf.to_vec()
    }

    fn hello(caps: ClientCapabilities) -> Vec<u8> {
        encoded(&FrameKind::Hello {
            client_name: "hub".to_owned(),
            protocol_major: 0,
            protocol_minor: 9,
            protocol_patch: 0,
            client_caps: caps,
        })
    }

    /// Decode every frame in `bytes`.
    fn frames(bytes: &[u8]) -> Vec<FrameKind> {
        let mut rest = bytes;
        let mut out = Vec::new();
        while !rest.is_empty() {
            let (frame, tail) = Decoder::new(rest).read_frame().expect("a whole frame");
            out.push(frame);
            rest = tail;
        }
        out
    }

    fn hello_origin(frame: &FrameKind) -> Option<SshOrigin> {
        let FrameKind::Hello { client_caps, .. } = frame else {
            panic!("expected HELLO, got {frame:?}");
        };
        client_caps.ssh_origin
    }

    #[test]
    fn the_origin_comes_from_ssh_connection() {
        assert_eq!(
            ssh_origin_from_env(Some("203.0.113.5 52144 198.51.100.7 22"), None),
            Some(origin("203.0.113.5:52144", Some("198.51.100.7:22")))
        );
        assert_eq!(
            ssh_origin_from_env(Some("2001:db8::1 40000 2001:db8::2 2222"), None),
            Some(origin("[2001:db8::1]:40000", Some("[2001:db8::2]:2222")))
        );
        assert_eq!(
            ssh_origin_from_env(Some("fe80::1%en0 40000 fe80::2%en0 22"), None),
            Some(origin("[fe80::1]:40000", Some("[fe80::2]:22"))),
            "a zone suffix is dropped"
        );
    }

    #[test]
    fn ssh_connection_wins_and_ssh_client_is_the_fallback() {
        let both = ssh_origin_from_env(
            Some("203.0.113.5 52144 198.51.100.7 22"),
            Some("10.0.0.9 1 22"),
        );
        assert_eq!(
            both,
            Some(origin("203.0.113.5:52144", Some("198.51.100.7:22")))
        );
        assert_eq!(
            ssh_origin_from_env(None, Some("203.0.113.5 52144 22")),
            Some(origin("203.0.113.5:52144", None)),
            "SSH_CLIENT names no server address"
        );
        assert_eq!(
            ssh_origin_from_env(Some("garbage"), Some("203.0.113.5 52144 22")),
            Some(origin("203.0.113.5:52144", None))
        );
    }

    #[test]
    fn outside_ssh_or_on_a_bad_value_nothing_is_announced() {
        assert_eq!(ssh_origin_from_env(None, None), None);
        for bad in [
            "",
            "203.0.113.5",
            "host 1 2 3",
            "203.0.113.5 99999 1.2.3.4 22",
        ] {
            assert_eq!(ssh_origin_from_env(Some(bad), Some(bad)), None, "{bad:?}");
        }
    }

    #[tokio::test]
    async fn the_hello_is_stamped_and_the_rest_left_for_the_splice() {
        let want = origin("203.0.113.5:52144", Some("198.51.100.7:22"));
        let mut input_bytes = hello(ClientCapabilities::new());
        input_bytes.extend_from_slice(b"after hello");
        let mut input = input_bytes.as_slice();
        let mut output = Vec::new();
        forward_hello(&mut input, &mut output, Some(want))
            .await
            .expect("forwards");
        let sent = frames(&output);
        assert_eq!(sent.len(), 1);
        assert_eq!(hello_origin(&sent[0]), Some(want));
        assert_eq!(input, b"after hello", "nothing past HELLO is consumed");
    }

    #[tokio::test]
    async fn pings_before_hello_pass_unchanged() {
        let want = origin("203.0.113.5:1", None);
        let ping = encoded(&FrameKind::Ping { nonce: 9 });
        let mut input_bytes = ping.clone();
        input_bytes.extend(hello(ClientCapabilities::new()));
        let mut input = input_bytes.as_slice();
        let mut output = Vec::new();
        forward_hello(&mut input, &mut output, Some(want))
            .await
            .expect("forwards");
        assert!(
            output.starts_with(&ping),
            "the PING is forwarded first, as sent"
        );
        let sent = frames(&output);
        assert_eq!(sent.len(), 2);
        assert_eq!(hello_origin(&sent[1]), Some(want));
    }

    /// Security regression: a HELLO padded to the pre-HELLO cap, so that the
    /// bridge's own stamp no longer fits, must still leave without the remote
    /// client's forged origin. The bridge never forwards the original frame.
    #[tokio::test]
    async fn an_oversized_hello_loses_its_forged_origin() {
        let cap = usize::try_from(MAX_PRE_HELLO_FRAME_LEN).expect("fits");
        let mut frame = hello(ClientCapabilities::new().with_ssh_origin(origin("1.2.3.4:1", None)));
        // Pad the body to exactly the cap with an unknown field: id 42 (1
        // byte), wire type (1 byte), and a 2-byte varint length.
        let pad = cap - (frame.len() - 4) - 4;
        let mut extra = BytesMut::new();
        phux_protocol::wire::encode::Encoder::new(&mut extra).write_field(42, &vec![0; pad]);
        frame.extend_from_slice(&extra);
        let length = u32::try_from(frame.len() - 4).expect("fits");
        frame[..4].copy_from_slice(&length.to_be_bytes());
        assert_eq!(frame.len() - 4, cap, "padded to exactly the cap");

        let bridge = origin("[2001:db8::1]:40000", Some("[2001:db8::2]:2222"));
        let mut input = frame.as_slice();
        let mut output = Vec::new();
        forward_hello(&mut input, &mut output, Some(bridge))
            .await
            .expect("forwards");
        let sent = frames(&output);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            hello_origin(&sent[0]),
            None,
            "the forged origin is gone and the stamp did not fit"
        );
    }

    #[tokio::test]
    async fn opening_frame_past_pre_hello_cap_passes_header_without_buffering_body()
    -> std::io::Result<()> {
        let over = (MAX_PRE_HELLO_FRAME_LEN + 1).to_be_bytes();
        let bytes = [over[0], over[1], over[2], over[3], 0x01, 0xff];
        let mut input = &bytes[..];
        let mut output = Vec::new();
        forward_hello(&mut input, &mut output, Some(origin("203.0.113.5:1", None))).await?;
        assert_eq!(output, over);
        assert_eq!(input, [0x01, 0xff]);
        Ok(())
    }

    /// Without an ssh environment the bridge still strips a client's own claim.
    #[tokio::test]
    async fn a_remote_clients_own_origin_is_removed() {
        let forged = hello(ClientCapabilities::new().with_ssh_origin(origin("10.0.0.1:1", None)));
        let mut input = forged.as_slice();
        let mut output = Vec::new();
        forward_hello(&mut input, &mut output, None)
            .await
            .expect("forwards");
        assert_eq!(output, hello(ClientCapabilities::new()));
    }

    #[tokio::test]
    async fn bytes_that_are_not_a_frame_pass_unchanged() {
        let bytes = [0u8, 0, 0, 0, 0x01, 0xff];
        let mut input = &bytes[..];
        let mut output = Vec::new();
        forward_hello(&mut input, &mut output, Some(origin("203.0.113.5:1", None)))
            .await
            .expect("forwards");
        assert_eq!(output, [0, 0, 0, 0], "the zero-length header goes through");
        assert_eq!(input, [0x01, 0xff], "and the splice carries the rest");
    }
}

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
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client_runtime::connection::NO_SERVER;
#[cfg(feature = "line2")]
use phux_client_runtime::connection::OLD_SERVER;
use phux_config::socket::default_socket_path;
use phux_protocol::wire::LENGTH_PREFIX_LEN;
use phux_protocol::wire::frame::{MAX_PRE_HELLO_FRAME_LEN, TYPE_PING};
use phux_protocol::wire::framing::decode_length_bounded;
use phux_protocol::wire::ssh_origin::{SshOrigin, restamp_hello};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// Idle reads are unlimited. A wedged peer must not keep the bridge alive
// forever after its SSH/WSL launcher closes while a write is backpressured.
/// The test of a real stuck pipe shortens it; a release does not read that.
fn write_timeout() -> Duration {
    let set = std::env::var("PHUX_BRIDGE_WRITE_TIMEOUT_MS");
    let set = set.ok().filter(|_| cfg!(debug_assertions));
    set.and_then(|ms| ms.parse().ok())
        .map_or(Duration::from_secs(30), Duration::from_millis)
}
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
                let at = socket_path.display();
                error!(
                    "stdio-bridge: {NO_SERVER} {at}: {err}{}",
                    old_beside(&socket_path)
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

/// Whoever called looks for 2.0, and this computer may still be in 1.x.
#[cfg(feature = "line2")]
fn old_beside(socket: &Path) -> String {
    let old = phux_server::server2::Old::beside(socket);
    old.map_or_else(String::new, |_| format!("; {OLD_SERVER}"))
}

#[cfg(not(feature = "line2"))]
const fn old_beside(_: &Path) -> &'static str {
    ""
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
        Ok(copied) => flush_with_deadline(&mut stdout, write_timeout())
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
        copy_with_write_deadline(&mut input, &mut to_server, write_timeout()).await
    };
    let mut outbound = std::pin::pin!(copy_with_write_deadline(
        &mut from_server,
        output,
        write_timeout()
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
                return write_with_deadline(output, &bytes, write_timeout()).await;
            }
            Opening::Frame(frame) => frame,
        };
        if frame.get(LENGTH_PREFIX_LEN) == Some(&TYPE_PING) {
            write_with_deadline(output, &frame, write_timeout()).await?;
            continue;
        }
        let stamped = restamp_hello(&frame, origin);
        return write_with_deadline(
            output,
            stamped.as_deref().unwrap_or(&frame),
            write_timeout(),
        )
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
#[path = "stdio_bridge_tests.rs"]
mod tests;

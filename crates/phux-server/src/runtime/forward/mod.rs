//! TCP port forwarding (`FORWARD_*`, behind `features_ext.FORWARD_TCP`;
//! `docs/ssh.md#forwarding-a-port`). Loopback by default; every command but
//! `FORWARD_LIST` is `INPUT`. Each is admitted on the dispatcher; an open,
//! read, or write then runs on its own task, so a slow dial or parked read
//! delays nothing else; a write answers after `write_all`, which is the
//! client's backpressure. The listener registry (`-R`, and announced `-L`
//! listeners) is in [`registry`] and server listeners in [`listen`].

pub(crate) mod agent;
pub(crate) mod listen;
pub(crate) mod registry;
mod slots;
pub(crate) mod stream;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unix_tests;

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use phux_protocol::forward::{ForwardChunk, ForwardOp};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use tokio_util::sync::CancellationToken;

pub(crate) use slots::Forwards;
use slots::{Closed, Lease, Reservation};
use stream::{ReadHalf, Stream, WriteHalf};

use super::commands::CommandContext;
use super::reply;
use crate::state::{ClientId, SharedState};

/// How long one read waits for bytes before answering with none.
const READ_IDLE: Duration = Duration::from_secs(20);
/// The whole of one dial, both loopback families included.
const DIAL_DEADLINE: Duration = Duration::from_secs(10);
/// How often a connection with forwards checks for abandoned ones.
const REAP_INTERVAL: Duration = Duration::from_secs(15);

/// Whether `command` runs here rather than in the command handler.
pub(crate) const fn is_forward(command: &Command) -> bool {
    matches!(command, Command::Forward { .. })
}

/// Admit `command` against `forwards` now; an admitted open, read, or
/// write then runs on its own task and answers `request_id` itself.
pub(in crate::runtime) async fn submit(
    ctx: CommandContext,
    forwards: &Forwards,
    request_id: u32,
    command: Command,
) {
    let out_tx = ctx.out_tx.clone();
    if let Some(result) = admit(ctx, forwards, request_id, command) {
        reply::send(&out_tx, request_id, result).await;
    }
}

/// Close every forward and listener of an ending connection, and withdraw
/// its ssh-agent offer.
pub(in crate::runtime) fn close_all(state: &SharedState, client: ClientId, forwards: &Forwards) {
    registry::withdraw(state, client);
    for closed in forwards.close_all() {
        audit_close(state, client, &closed, "disconnected");
    }
    agent::withdraw(state, client);
}

/// `Some` is the answer now; `None` means a spawned task answers.
fn admit(
    ctx: CommandContext,
    forwards: &Forwards,
    request_id: u32,
    command: Command,
) -> Option<CommandResult> {
    let Command::Forward { op } = command else {
        return Some(CommandResult::error(
            ErrorCode::InternalError,
            "not a forward command",
        ));
    };
    if matches!(op, ForwardOp::AgentOffer | ForwardOp::AgentReply { .. }) {
        return Some(agent::admit(&ctx, op));
    }
    if !ctx.state.with(|s| s.config().forward.tcp) {
        return Some(CommandResult::error(
            ErrorCode::Unsupported,
            "TCP forwarding is turned off on this server (`[forward] tcp = false`)",
        ));
    }
    match op {
        ForwardOp::Open { .. }
        | ForwardOp::OpenUnix { .. }
        | ForwardOp::Read { .. }
        | ForwardOp::Write { .. } => admit_stream(ctx, forwards, request_id, op).err(),
        // Binding may probe a held port: off the dispatcher.
        ForwardOp::Listen { spec } => {
            let forwards = forwards.clone();
            tokio::task::spawn_local(async move {
                let token = ctx.token.clone();
                // Dropped with its connection: its sockets close, nothing
                // registers.
                let result = tokio::select! {
                    biased;
                    () = token.cancelled() => return,
                    result = listen::listen(&ctx, &forwards, spec) => result,
                };
                reply::send(&ctx.out_tx, request_id, result).await;
            });
            None
        }
        op => Some(answer(&ctx, forwards, op)),
    }
}

/// Admit an open, read, or write, whose spawned task answers.
fn admit_stream(
    ctx: CommandContext,
    forwards: &Forwards,
    request_id: u32,
    op: ForwardOp,
) -> Result<(), CommandResult> {
    match op {
        ForwardOp::Open { addr, port } => {
            let allow = ctx.state.with(|s| s.config().forward.allow.clone());
            let dial = admit_open(forwards, &addr, port, &allow)?;
            spawn_open(ctx, forwards, request_id, dial);
        }
        ForwardOp::OpenUnix { path } => {
            let allow = ctx.state.with(|s| s.config().forward.allow.clone());
            let dial = admit_open_unix(forwards, &path, &allow)?;
            spawn_open(ctx, forwards, request_id, dial);
        }
        ForwardOp::Read { id, max_bytes } => {
            let lease = admit_read(forwards, id, max_bytes)?;
            tokio::task::spawn_local(async move {
                let result = read(&ctx, lease, max_bytes, READ_IDLE).await;
                reply::send(&ctx.out_tx, request_id, result).await;
            });
        }
        ForwardOp::Write { id, bytes, fin } => {
            let lease = forwards.lease_write(id)?;
            tokio::task::spawn_local(async move {
                let result = write(&ctx, lease, &bytes, fin).await;
                reply::send(&ctx.out_tx, request_id, result).await;
            });
        }
        _ => {
            return Err(CommandResult::error(
                ErrorCode::InternalError,
                "not a forward stream command",
            ));
        }
    }
    Ok(())
}

/// The answer to a close or a registry command, decided on the dispatcher.
fn answer(ctx: &CommandContext, forwards: &Forwards, op: ForwardOp) -> CommandResult {
    match op {
        ForwardOp::Close { id } => {
            if let Some(closed) = forwards.close(id) {
                audit_close(&ctx.state, ctx.client_id, &closed, "closed");
            }
            CommandResult::Ok
        }
        ForwardOp::Announce { spec } => registry::announce(ctx, spec),
        ForwardOp::List => registry::list(&ctx.state),
        ForwardOp::Stop { listener } => registry::stop(ctx, listener),
        _ => CommandResult::error(ErrorCode::InternalError, "not a forward command"),
    }
}

/// Where an admitted open dials.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// This machine's loopback, or an allow-listed address: tried in order.
    Addrs(Vec<SocketAddr>),
    /// An allow-listed `host:port` the server's own configuration names.
    Name(String),
    /// An allow-listed Unix socket, spelled as the configuration spells it.
    Unix(String),
}

/// The dial for the Unix socket at `path`, or the refusal: only an absolute
/// path `allow` spells out exactly. There is no default one, and the path is
/// compared as text, so nothing the client names is resolved or followed.
pub(crate) fn unix_target(path: &str, allow: &[String]) -> Result<Target, CommandResult> {
    if !path.starts_with('/') {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a Unix socket forward names an absolute path",
        ));
    }
    if !allow.iter().any(|listed| listed == path) {
        return Err(CommandResult::error(
            ErrorCode::PermissionDenied,
            format!(
                "{path} is not a Unix socket this server's `[forward] allow` lists: phux reaches \
                 only the socket paths that list spells out"
            ),
        ));
    }
    Ok(Target::Unix(path.to_owned()))
}

fn admit_open_unix(
    forwards: &Forwards,
    path: &str,
    allow: &[String],
) -> Result<Dial, CommandResult> {
    let target = unix_target(path, allow)?;
    let label = format!("unix:{path}");
    Ok(Dial {
        reservation: forwards.reserve(label.clone())?,
        target,
        label,
        action: "FORWARD_OPEN_UNIX",
    })
}

/// The dial for `addr:port`, or the refusal. Nothing the client names is
/// ever looked up: `localhost` and any `NAME.localhost` (RFC 6761) are this
/// machine's two loopback addresses, and any other name must be one
/// `allow` spells out.
pub(crate) fn target(addr: &str, port: u16, allow: &[String]) -> Result<Target, CommandResult> {
    if let Err(err) = phux_config::machine_policy::MachinePolicy::read().hostname(addr) {
        return Err(CommandResult::error(
            ErrorCode::Unavailable,
            err.to_string(),
        ));
    }
    if port == 0 {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a forward needs a port",
        ));
    }
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    match addr {
        _ if phux_protocol::forward::is_localhost_name(addr) => {
            return Ok(Target::Addrs(vec![v4, v6]));
        }
        "127.0.0.1" => return Ok(Target::Addrs(vec![v4])),
        "::1" => return Ok(Target::Addrs(vec![v6])),
        _ => {}
    }
    let literal = literal(addr, port);
    if !allow.contains(&literal) {
        return Err(CommandResult::error(
            ErrorCode::PermissionDenied,
            format!(
                "{literal} is not on this server's loopback: phux forwards only to localhost, \
                 127.0.0.1, or ::1 unless the server's `[forward] allow` lists the target"
            ),
        ));
    }
    Ok(literal
        .parse()
        .map_or(Target::Name(literal), |addr| Target::Addrs(vec![addr])))
}

/// `host:port`, with an IPv6 address bracketed, as `allow` spells a target.
pub(crate) fn literal(addr: &str, port: u16) -> String {
    if addr.contains(':') {
        format!("[{addr}]:{port}")
    } else {
        format!("{addr}:{port}")
    }
}

/// An admitted open: its slot, where it dials, the name of that, and the
/// command it is audited as.
struct Dial {
    reservation: Reservation,
    target: Target,
    label: String,
    action: &'static str,
}

fn admit_open(
    forwards: &Forwards,
    addr: &str,
    port: u16,
    allow: &[String],
) -> Result<Dial, CommandResult> {
    let target = target(addr, port, allow)?;
    let label = literal(addr, port);
    Ok(Dial {
        reservation: forwards.reserve(label.clone())?,
        target,
        label,
        action: "FORWARD_OPEN",
    })
}

fn admit_read(
    forwards: &Forwards,
    id: u64,
    max_bytes: u32,
) -> Result<Lease<ReadHalf>, CommandResult> {
    if max_bytes == 0 {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a forward read must ask for at least one byte",
        ));
    }
    forwards.lease_read(id)
}

/// Run a dial; the connection's cancellation drops it and its slot.
fn spawn_open(ctx: CommandContext, forwards: &Forwards, request_id: u32, dial: Dial) {
    ensure_reaper(&ctx.state, ctx.client_id, &ctx.token, forwards);
    tokio::task::spawn_local(async move {
        let token = ctx.token.clone();
        let result = tokio::select! {
            biased;
            () = token.cancelled() => return,
            opened = open(&ctx, dial.reservation, dial.label, dial.action, connect(dial.target), DIAL_DEADLINE) => opened,
        };
        reply::send(&ctx.out_tx, request_id, result).await;
    });
}

/// Start the connection's reaper unless one runs: the first forward, dialed
/// or accepted, starts it.
fn ensure_reaper(
    state: &SharedState,
    client: ClientId,
    token: &CancellationToken,
    forwards: &Forwards,
) {
    if forwards.claim_reaper() {
        spawn_reaper(state.clone(), client, token.clone(), forwards.clone());
    }
}

/// Close abandoned forwards every [`REAP_INTERVAL`] until the connection
/// ends or holds none; the next open starts another reaper.
fn spawn_reaper(
    state: SharedState,
    client: ClientId,
    token: CancellationToken,
    forwards: Forwards,
) {
    tokio::task::spawn_local(async move {
        loop {
            tokio::select! {
                biased;
                () = token.cancelled() => break,
                () = tokio::time::sleep(REAP_INTERVAL) => {}
            }
            for closed in forwards.reap(tokio::time::Instant::now()) {
                audit_close(&state, client, &closed, "idle");
            }
            if forwards.is_empty() {
                break;
            }
        }
        forwards.release_reaper();
    });
}

/// Finish an admitted open once `connecting` does, or refuse it at
/// `deadline`.
async fn open(
    ctx: &CommandContext,
    reservation: Reservation,
    label: String,
    action: &'static str,
    connecting: impl Future<Output = std::io::Result<Stream>>,
    deadline: Duration,
) -> CommandResult {
    let stream = match tokio::time::timeout(deadline, connecting).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(err)) => {
            return CommandResult::error(
                ErrorCode::Unavailable,
                format!("could not connect to {label}: {err}"),
            );
        }
        Err(_) => {
            return CommandResult::error(
                ErrorCode::Unavailable,
                format!("no answer from {label} within {} s", deadline.as_secs()),
            );
        }
    };
    stream.set_nodelay();
    let id = reservation.id();
    if !reservation.fulfill(stream) {
        return slots::not_open(id);
    }
    if crate::audit::enabled() {
        let actor = ctx.state.with(|s| s.audit_actor(ctx.client_id));
        crate::audit::emit(
            crate::audit::Kind::ForwardOpen,
            actor,
            action,
            Some(label),
            crate::audit::Outcome::Allowed,
            serde_json::json!({ "client": ctx.client_id.0, "forward": id }),
        );
    }
    CommandResult::OkWith(CommandValue::ForwardOpened(id))
}

pub(crate) async fn connect(target: Target) -> std::io::Result<Stream> {
    let policy = phux_config::machine_policy::MachinePolicy::read();
    policy.transport("forward", None)?;
    match target {
        Target::Name(name) => {
            let (host, port) = name
                .rsplit_once(':')
                .ok_or(std::io::ErrorKind::InvalidInput)?;
            let port = port.parse().map_err(|_| std::io::ErrorKind::InvalidInput)?;
            phux_dial::network::tcp("forward", host, port)
                .await
                .map(Stream::from)
        }
        Target::Unix(path) => UnixStream::connect(path).await.map(Stream::from),
        Target::Addrs(addrs) => {
            let mut last = None;
            for addr in addrs {
                policy.address(false, Some(addr.ip()))?;
                match TcpStream::connect(addr).await {
                    Ok(stream) => return Ok(stream.into()),
                    Err(err) => last = Some(err),
                }
            }
            Err(last.unwrap_or_else(|| std::io::ErrorKind::AddrNotAvailable.into()))
        }
    }
}

/// Read what the target has sent, up to `max_bytes`: at least one byte,
/// the end, or, after `idle`, nothing. A close during the read ends it; a
/// failed read ends the forward.
async fn read(
    ctx: &CommandContext,
    mut lease: Lease<ReadHalf>,
    max_bytes: u32,
    idle: Duration,
) -> CommandResult {
    let closed = lease.closed();
    let mut bytes = vec![0; usize::try_from(max_bytes).unwrap_or(usize::MAX)];
    let first = tokio::select! {
        biased;
        () = closed.cancelled() => return slots::not_open(lease.id()),
        first = tokio::time::timeout(idle, lease.half.read(&mut bytes)) => first,
    };
    let (mut filled, mut eof) = match first {
        Err(_) => (0, false),
        Ok(Ok(read)) => (read, read == 0),
        Ok(Err(err)) => return failed(ctx, lease, &err),
    };
    // Whatever else already arrived rides in the same answer.
    while filled > 0 && filled < bytes.len() && !eof {
        match lease.half.try_read(&mut bytes[filled..]) {
            Ok(0) => eof = true,
            Ok(read) => filled += read,
            Err(_) => break,
        }
    }
    bytes.truncate(filled);
    lease.finish(filled);
    CommandResult::OkWith(CommandValue::ForwardChunk(ForwardChunk { bytes, eof }))
}

/// Write all of `bytes` to the target, then with `fin` shut the write half
/// down. Answered only once that is done.
async fn write(
    ctx: &CommandContext,
    mut lease: Lease<WriteHalf>,
    bytes: &[u8],
    fin: bool,
) -> CommandResult {
    let closed = lease.closed();
    let written = tokio::select! {
        biased;
        () = closed.cancelled() => return slots::not_open(lease.id()),
        written = async {
            lease.half.write_all(bytes).await?;
            if fin {
                lease.half.shutdown().await?;
            }
            Ok(())
        } => written,
    };
    match written {
        Ok(()) => {
            lease.finish(bytes.len(), fin);
            CommandResult::Ok
        }
        Err(err) => failed(ctx, lease, &err),
    }
}

/// The target's side of `lease`'s forward failed: close it and say why.
fn failed<H>(ctx: &CommandContext, lease: Lease<H>, err: &std::io::Error) -> CommandResult {
    let id = lease.id();
    if let Some(closed) = lease.fail() {
        audit_close(&ctx.state, ctx.client_id, &closed, "error");
    }
    CommandResult::error(ErrorCode::Unavailable, format!("forward {id} ended: {err}"))
}

/// `forward.close`: the byte counts each way and why, never the bytes.
fn audit_close(state: &SharedState, client: ClientId, closed: &Closed, reason: &str) {
    if !crate::audit::enabled() {
        return;
    }
    let actor = state.with(|s| s.audit_actor(client));
    crate::audit::emit(
        crate::audit::Kind::ForwardClose,
        actor,
        "FORWARD_CLOSE",
        Some(closed.target.clone()),
        crate::audit::Outcome::Allowed,
        serde_json::json!({
            "client": client.0,
            "forward": closed.id,
            "sent": closed.sent,
            "received": closed.received,
            "reason": reason,
        }),
    );
}

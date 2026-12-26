//! `phux creator run`: a creator program behind the 2.0 JSON-line door.
//!
//! Only the separate greeting probe reads a message. The program's connection
//! is copied in both directions as it is. Only the last that the server said is
//! kept, to say why it let the program go.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use nix::sys::signal::killpg;
use nix::unistd::Pid;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ErrorCode;
use phux_protocol::wire::framing::split_frame;
use phux_resource::proc_query;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::task::{JoinError, JoinHandle};

use super::{CreatorAction, CreatorArgs};

const HELLO_WITHIN: Duration = Duration::from_secs(10);
/// After a connection was there, a hello this slow is the server being away.
const HELLO_AGAIN: Duration = Duration::from_secs(1);
const END_WITHIN: Duration = Duration::from_secs(5);
const TERM_WITHIN: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LONGEST_RETRY: Duration = Duration::from_secs(5);
/// After the program exits, how long its last bytes may take to leave the pipe.
/// A grandchild may still hold the pipe open.
const DRAIN_WITHIN: Duration = Duration::from_secs(2);
/// How much of the last that a server said is kept.
const KEPT: usize = 16 * 1024;

pub(crate) fn run(args: CreatorArgs, socket: Option<PathBuf>) -> ExitCode {
    let CreatorAction::Run { program } = args.action;
    let Some((program, args)) = program.split_first() else {
        error!("creator run: PROGRAM is required");
        return ExitCode::from(2);
    };
    let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let runtime = match crate::commands::cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    runtime.block_on(supervise(&socket, program, args))
}

async fn supervise(socket: &Path, program: &OsStr, args: &[OsString]) -> ExitCode {
    let mut ends = match Ends::new() {
        Ok(ends) => ends,
        Err(why) => return failure("watching for signals", &why),
    };
    let mut retry = FIRST_RETRY;
    let mut was_connected = false;
    // The server instance that ended the last connection. The probe does not
    // read the program's bytes: the same instance still answering means it let
    // this program go.
    let mut let_go = None;
    let last = LastSaid::default();
    loop {
        let hello_within = if was_connected {
            HELLO_AGAIN
        } else {
            HELLO_WITHIN
        };
        let connected = match connect(socket, hello_within).await {
            Ok(door) => door,
            Err(why) => {
                if let Some(code) = away(
                    &mut ends,
                    why,
                    was_connected && can_come_back(socket),
                    retry,
                )
                .await
                {
                    return code;
                }
                retry = next_pause(retry);
                continue;
            }
        };
        // A server that is leaving may still answer once. The same instance
        // after a pause is one that let this program go.
        let door = if let_go == Some(connected.server) {
            let seen = connected.server;
            if let Some(code) = ends.again(retry).await {
                return signal_code(code);
            }
            match connect(socket, hello_within).await {
                Ok(again) if again.server == seen => {
                    let why = last
                        .refusal()
                        .map_or_else(String::new, |why| format!(": {why}"));
                    error!("creator run: the server let this program go{why}");
                    return ExitCode::FAILURE;
                }
                Ok(again) => again,
                Err(why) => {
                    if let Some(code) = away(&mut ends, why, can_come_back(socket), retry).await {
                        return code;
                    }
                    retry = next_pause(retry);
                    continue;
                }
            }
        } else {
            connected
        };
        was_connected = true;
        let server = door.server;
        let began = Instant::now();
        let child = match start(program, args) {
            Ok(child) => child,
            Err(why) => {
                error!(
                    "creator run: cannot start {}: {why}",
                    program.to_string_lossy()
                );
                return ExitCode::FAILURE;
            }
        };
        match run_program(child, door.stream, &last, &mut ends).await {
            ProgramEnd::Exited(status) => return exit_status(status),
            // `Ends` already counted 128 + the signal.
            ProgramEnd::Signaled(code) => return signal_code(code),
            ProgramEnd::Failed(why) => return failure("waiting for the program", &why),
            ProgramEnd::ServerGone => {
                let_go = Some(server);
                // A flicker must not start the wait over. Only a run that lasted does.
                if began.elapsed() >= retry {
                    retry = FIRST_RETRY;
                }
            }
        }
    }
}

/// A server that is replaced or started again keeps its folder. Where that is
/// gone, no other comes.
fn can_come_back(socket: &Path) -> bool {
    let folder = socket.parent();
    // `phux.sock` alone is in the folder that this runs in.
    folder.is_some_and(|folder| folder.as_os_str().is_empty() || folder.exists())
}

/// `None` after a pause, so the caller tries again. A code ends the command.
async fn away(
    ends: &mut Ends,
    why: ConnectError,
    waits: bool,
    retry: Duration,
) -> Option<ExitCode> {
    if matches!(why, ConnectError::Legacy) {
        error!("creators need a phux 2.0 server, and this one is 1.x");
        return Some(ExitCode::FAILURE);
    }
    if waits && why.is_away() {
        warn!("creator run: {why}; waiting for the server");
        return ends.again(retry).await.map(signal_code);
    }
    Some(failure("connecting to the server", &why))
}

fn start(program: &OsStr, args: &[OsString]) -> io::Result<Child> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        // Its own group, so that what it started ends with it.
        .process_group(0)
        .spawn()
}

/// One connection known to be a 2.0 server, and which instance answered.
struct Door {
    stream: UnixStream,
    server: wire::InstanceId,
}

/// One connection known to be a 2.0 server, found without touching its stream.
async fn connect(socket: &Path, hello_within: Duration) -> Result<Door, ConnectError> {
    let mut probe = UnixStream::connect(socket).await?;
    let hello = wire::client::Hello::new("phux-creator-run");
    let hello = wire::client::FromClient::Hello(hello);
    let answer = tokio::time::timeout(hello_within, async {
        let mut out = BytesMut::new();
        hello.encode(&mut out)?;
        probe.write_all(&out).await?;
        read_hello(&mut probe).await
    })
    .await
    .map_err(|_| ConnectError::Slow)??;
    match answer {
        ToClient::HelloOk(hello) if hello.major == wire::VERSION.major => Ok(Door {
            stream: UnixStream::connect(socket).await?,
            server: hello.server,
        }),
        ToClient::Failed(failed) if failed.code == ErrorCode::VersionIncompatible => {
            Err(ConnectError::Legacy)
        }
        other => Err(ConnectError::Protocol(format!(
            "the server's hello was not understood: {other:?}"
        ))),
    }
}

async fn read_hello(stream: &mut UnixStream) -> Result<ToClient, ConnectError> {
    let mut bytes = BytesMut::new();
    let frame = loop {
        if let Some(frame) = split_frame(&mut bytes).map_err(io::Error::other)? {
            break frame.freeze();
        }
        if stream.read_buf(&mut bytes).await? == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
    };
    let answer =
        wire::FromServer::decode(&frame).map_err(|why| ConnectError::Protocol(why.to_string()))?;
    let wire::FromServer::Client(answer) = answer else {
        return Err(ConnectError::Protocol(
            "the server answered as though to a creator".to_owned(),
        ));
    };
    Ok(answer)
}

#[derive(Debug)]
enum ConnectError {
    Legacy,
    Io(io::Error),
    /// Hello was not answered in time. After a connection was there, this is
    /// the server being away, not a reason to stop.
    Slow,
    Protocol(String),
}

impl ConnectError {
    const fn is_away(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Slow)
    }
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Legacy => f.write_str("the server speaks 1.x"),
            Self::Io(why) => why.fmt(f),
            Self::Slow => f.write_str("the server did not answer hello"),
            Self::Protocol(why) => f.write_str(why),
        }
    }
}

impl From<io::Error> for ConnectError {
    fn from(why: io::Error) -> Self {
        Self::Io(why)
    }
}

impl From<wire::Fault> for ConnectError {
    fn from(why: wire::Fault) -> Self {
        Self::Protocol(why.to_string())
    }
}

enum ProgramEnd {
    Exited(ExitStatus),
    ServerGone,
    Signaled(i32),
    Failed(io::Error),
}

/// The last bytes that a server sent.
#[derive(Debug, Clone, Default)]
struct LastSaid(Arc<Mutex<Vec<u8>>>);

impl LastSaid {
    fn kept(&self) -> MutexGuard<'_, Vec<u8>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clear(&self) {
        self.kept().clear();
    }

    fn add(&self, bytes: &[u8]) {
        let mut kept = self.kept();
        kept.extend_from_slice(bytes);
        let over = kept.len().saturating_sub(KEPT);
        kept.drain(..over);
    }

    /// Why the server refused, when that is the last it said.
    fn refusal(&self) -> Option<String> {
        #[derive(serde::Deserialize)]
        struct Refused {
            r#type: String,
            why: Vec<String>,
        }
        let kept = self.kept().clone();
        let line = kept.trim_ascii_end().rsplit(|byte| *byte == b'\n').next()?;
        let said: Refused = serde_json::from_slice(line).ok()?;
        (said.r#type == "creator_refused").then(|| said.why.join("; "))
    }
}

/// Carries bytes one way, and gives back the program's side of it with the
/// answer. Closed here, that would end a program which ends with its input or
/// cannot write, and pass for its own end before the server is seen to be gone.
type Pump<Side> = JoinHandle<(io::Result<u64>, Side)>;

async fn pass(
    mut from: OwnedReadHalf,
    mut to: ChildStdin,
    last: LastSaid,
) -> (io::Result<u64>, ChildStdin) {
    (pass_all(&mut from, &mut to, &last).await, to)
}

async fn pass_out(
    mut from: ChildStdout,
    mut to_server: OwnedWriteHalf,
) -> (io::Result<u64>, ChildStdout) {
    (tokio::io::copy(&mut from, &mut to_server).await, from)
}

async fn pass_all(
    from: &mut OwnedReadHalf,
    to: &mut ChildStdin,
    last: &LastSaid,
) -> io::Result<u64> {
    let mut bytes = vec![0; 64 * 1024];
    let mut passed = 0;
    loop {
        let read = from.read(&mut bytes).await?;
        if read == 0 {
            return Ok(passed);
        }
        // Before the program has it: one that is gone reads nothing.
        last.add(&bytes[..read]);
        to.write_all(&bytes[..read]).await?;
        passed += read as u64;
    }
}

/// Carry bytes until the program or server ends, or a person asks to leave.
async fn run_program(
    mut child: Child,
    stream: UnixStream,
    last: &LastSaid,
    ends: &mut Ends,
) -> ProgramEnd {
    let (from_server, to_server) = stream.into_split();
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return ProgramEnd::Failed(io::Error::other("the program's pipes are missing"));
    };
    last.clear();
    let mut inbound = tokio::spawn(pass(from_server, stdin, last.clone()));
    let mut outbound = tokio::spawn(pass_out(stdout, to_server));
    let (mut inbound_up, mut outbound_up) = (true, true);
    // Stdout reached EOF. A later close of the socket is that, not the server.
    let mut child_closed_out = false;
    let end = loop {
        // The program's own exit wins when it and the connection end together.
        tokio::select! {
            biased;
            status = child.wait() => {
                break match status {
                    Ok(status) => ProgramEnd::Exited(status),
                    Err(why) => ProgramEnd::Failed(why),
                };
            }
            signal = ends.next() => break ProgramEnd::Signaled(signal),
            answer = &mut inbound, if inbound_up => {
                inbound_up = false;
                let is_lost = inbound_lost(&answer);
                // Its input ends now that this is judged.
                drop(answer);
                if is_lost {
                    if let Some(end) = closed_out(&mut child, child_closed_out).await {
                        break end;
                    }
                    break ProgramEnd::ServerGone;
                }
            }
            answer = &mut outbound, if outbound_up => {
                outbound_up = false;
                if outbound_lost(&answer) {
                    break ProgramEnd::ServerGone;
                }
                child_closed_out = true;
            }
        }
    };
    // The exit wins the select while the last bytes are still in the pipe.
    // A grandchild may hold that pipe, so this does not wait forever.
    if matches!(end, ProgramEnd::Exited(_)) && outbound_up {
        drain_outbound(&mut outbound).await;
        outbound_up = false;
    }
    // A pump the select already joined must not be polled again.
    stop_pumps(inbound, outbound, inbound_up, outbound_up).await;
    if matches!(end, ProgramEnd::Exited(_)) {
        return end;
    }
    stop_child(&mut child).await;
    end
}

/// Stdout already ended. The program's exit is the answer if it comes promptly.
/// One that stays up was let go: do not wait on it here.
async fn closed_out(child: &mut Child, closed: bool) -> Option<ProgramEnd> {
    if !closed {
        return None;
    }
    match tokio::time::timeout(END_WITHIN, child.wait()).await {
        Ok(Ok(status)) => Some(ProgramEnd::Exited(status)),
        Ok(Err(why)) => Some(ProgramEnd::Failed(why)),
        Err(_) => None,
    }
}

fn inbound_lost<Side>(answer: &Result<(io::Result<u64>, Side), JoinError>) -> bool {
    match answer {
        // EOF is the server's. A broken pipe is only a child that closed stdin.
        Ok((Err(why), _)) => why.kind() != io::ErrorKind::BrokenPipe,
        Ok((Ok(_), _)) | Err(_) => true,
    }
}

const fn outbound_lost<Side>(answer: &Result<(io::Result<u64>, Side), JoinError>) -> bool {
    // EOF here is the child's stdout, which need not mean that the process ended.
    matches!(answer, Ok((Err(_), _)) | Err(_))
}

async fn drain_outbound(outbound: &mut Pump<ChildStdout>) {
    if tokio::time::timeout(DRAIN_WITHIN, &mut *outbound)
        .await
        .is_err()
    {
        outbound.abort();
        drop(outbound.await);
    }
}

async fn stop_pumps(
    inbound: Pump<ChildStdin>,
    outbound: Pump<ChildStdout>,
    inbound_up: bool,
    outbound_up: bool,
) {
    if inbound_up {
        inbound.abort();
        drop(inbound.await);
    }
    if outbound_up {
        outbound.abort();
        drop(outbound.await);
    }
}

/// Close stdin with the pumps, then give the program both chances to end: that
/// and SIGTERM. What it started, as a shell does with a pipeline, ends with it.
async fn stop_child(child: &mut Child) {
    let group = child.id().and_then(|pid| i32::try_from(pid).ok());
    let tell = |signal| {
        if let Some(group) = group {
            let _ = killpg(Pid::from_raw(group), signal);
        }
    };
    let ended = wait_within(child, END_WITHIN).await;
    tell(nix::sys::signal::Signal::SIGTERM);
    if ended || wait_within(child, TERM_WITHIN).await {
        return;
    }
    tell(nix::sys::signal::Signal::SIGKILL);
    drop(child.wait().await);
}

async fn wait_within(child: &mut Child, within: Duration) -> bool {
    matches!(tokio::time::timeout(within, child.wait()).await, Ok(Ok(_)))
}

struct Ends {
    interrupt: Signal,
    terminate: Signal,
    /// The terminal is gone. Nothing under `nohup`.
    hangup: Option<Signal>,
}

impl Ends {
    fn new() -> io::Result<Self> {
        let hangup = SignalKind::hangup();
        let is_heard = !proc_query::ignores(hangup.as_raw_value());
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            hangup: is_heard.then(|| signal(hangup)).transpose()?,
        })
    }

    async fn next(&mut self) -> i32 {
        let hangup = async {
            match &mut self.hangup {
                Some(hangup) => hangup.recv().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = self.interrupt.recv() => 130,
            _ = self.terminate.recv() => 143,
            _ = hangup => 129,
        }
    }

    async fn again(&mut self, retry: Duration) -> Option<i32> {
        tokio::select! {
            signal = self.next() => Some(signal),
            () = tokio::time::sleep(retry) => None,
        }
    }
}

fn next_pause(retry: Duration) -> Duration {
    (retry * 2).min(LONGEST_RETRY)
}

fn signal_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn exit_status(status: ExitStatus) -> ExitCode {
    use std::os::unix::process::ExitStatusExt as _;
    let code = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1));
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn failure(doing: &str, why: &impl std::fmt::Display) -> ExitCode {
    error!("creator run: {doing}: {why}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_comes_back_only_where_its_folder_is() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        assert!(can_come_back(Path::new("phux2.sock")));
        assert!(can_come_back(&home.path().join("phux2.sock")));
        assert!(!can_come_back(&home.path().join("gone/phux2.sock")));
        Ok(())
    }

    #[tokio::test]
    async fn a_program_that_ends_with_its_input_outlives_the_server_until_that_is_judged()
    -> io::Result<()> {
        let (server, here) = UnixStream::pair()?;
        let mut child = start(OsStr::new("cat"), &[])?;
        let stdin = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        drop(server);
        let (answer, stdin) = pass(here.into_split().0, stdin, LastSaid::default()).await;
        assert_eq!(answer?, 0);
        assert!(!wait_within(&mut child, Duration::from_millis(200)).await);
        drop(stdin);
        assert!(wait_within(&mut child, END_WITHIN).await);
        Ok(())
    }

    #[tokio::test]
    async fn a_program_that_writes_outlives_the_server_until_that_is_judged() -> io::Result<()> {
        let (server, here) = UnixStream::pair()?;
        let mut child = start(OsStr::new("yes"), &[])?;
        let stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        drop(server);
        let (answer, stdout) = pass_out(stdout, here.into_split().1).await;
        assert!(answer.is_err());
        assert!(!wait_within(&mut child, Duration::from_millis(200)).await);
        drop(stdout);
        assert!(wait_within(&mut child, END_WITHIN).await);
        Ok(())
    }
}

//! The keeper: the one process that opens a host's work store.
//!
//! The keeper takes the store lock, binds the store's socket, and answers
//! one request per connection, in arrival order. Holding the lock is what
//! makes it the only writer; clients never open the store themselves. A
//! request waiting for mail is parked, not answered, until mail for its
//! reader is sent, its deadline passes, or its client hangs up. It
//! exits after `idle_exit` without a request, when a request comes from a
//! different build, when its store or socket is deleted, and after reporting a
//! store that would not open.

use std::fs;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec};

use crate::error::Error;
use crate::lock;
use crate::store::{Store, lock_path, store_path};
use crate::wire::{BUILD, Envelope, Fault, MAX_LINE, Request, Response};

mod own;
mod waiters;
use own::{Own, PidFile, Socket};
use waiters::Waiters;

/// How long one connection may take to send its request or read its reply.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// The same for one a leaving keeper finds queued: a new keeper is waiting for
/// the store.
const QUEUED_TIMEOUT: Duration = Duration::from_millis(100);
/// How often a keeper with nothing to do looks whether its files are there.
const LOOKS_EVERY: Duration = Duration::from_secs(5);

/// Where a host's store and its keeper's socket live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// The SQLite file.
    pub store: PathBuf,
    /// The keeper's Unix socket.
    pub socket: PathBuf,
}

impl Endpoint {
    /// The store under `state_dir` and a socket under `runtime_dir` named
    /// for that store, so two state directories never share a keeper.
    #[must_use]
    pub fn new(state_dir: &Path, runtime_dir: &Path) -> Self {
        let store = store_path(state_dir);
        let socket = runtime_dir.join(format!(
            "work-{:016x}.sock",
            fnv1a(store.as_os_str().as_encoded_bytes())
        ));
        Self { store, socket }
    }
}

/// Why [`run_keeper`] returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeeperExit {
    /// No request arrived for the idle period.
    Idle,
    /// Another keeper holds the store.
    AlreadyRunning,
    /// A request came from another build; that build starts its own keeper.
    Stale,
    /// Its store, lock or socket was deleted or replaced, so callers find
    /// another or none.
    Gone,
    /// The store would not open. The first caller got the error.
    StoreFailed,
}

/// Serve `endpoint` until one of the [`KeeperExit`] conditions.
///
/// `on_serving` runs once the socket is bound and the store is open, before
/// the accept loop. The keeper stays up past `idle_exit` while any objective
/// is `working` or `queued`.
///
/// # Errors
///
/// The lock, socket, or poll failed before or while serving.
pub fn run_keeper(endpoint: &Endpoint, idle_exit: Duration) -> Result<KeeperExit, Error> {
    run_keeper_with(endpoint, idle_exit, || {}, || true)
}

/// [`run_keeper`] with a hook invoked once this process is the keeper, and
/// `server_alive`, asked at each idle deadline: open work holds the keeper
/// only while the server it projects for is still there.
///
/// # Errors
///
/// The lock, socket, or poll failed before or while serving.
pub fn run_keeper_with(
    endpoint: &Endpoint,
    idle_exit: Duration,
    on_serving: impl FnOnce() + Send,
    server_alive: impl Fn() -> bool,
) -> Result<KeeperExit, Error> {
    if let Some(parent) = nonempty_parent(&endpoint.store) {
        fs::create_dir_all(parent)?;
        lock::set_private_dir(parent)?;
    }
    let lock = match lock::acquire(&lock_path(&endpoint.store), false) {
        Ok(lock) => lock,
        Err(Error::Busy) => return Ok(KeeperExit::AlreadyRunning),
        Err(err) => return Err(err),
    };
    let own_lock = Own::open(&lock_path(&endpoint.store), lock.file())?;
    if let Some(parent) = nonempty_parent(&endpoint.socket) {
        fs::create_dir_all(parent)?;
    }
    // Another keeper may have the path of a lock that was deleted meanwhile.
    if !own_lock.is_there() {
        return Ok(KeeperExit::Gone);
    }
    // The lock means no other keeper serves this store, so a socket here is
    // left over from one that died.
    match fs::remove_file(&endpoint.socket) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let listener = UnixListener::bind(&endpoint.socket)?;
    let own_socket = Own::at(&endpoint.socket)?;
    let socket = Socket(&own_socket);
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&endpoint.socket, fs::Permissions::from_mode(0o600))?;
    }
    let mut store = match Store::open_held(&endpoint.store) {
        Ok(store) => store,
        Err(err) => {
            let own = [&own_lock, &own_socket];
            if let Event::Connection(stream) =
                next_event(&listener, &Waiters::default(), idle_exit, &own)?
            {
                refuse(&stream, Fault::from(err));
            }
            return Ok(KeeperExit::StoreFailed);
        }
    };
    let own_store = Own::at(&endpoint.store)?;
    let own = [&own_lock, &own_store, &own_socket];
    // Without the socket, what is written is still kept.
    let is_kept = || own_lock.is_there() && own_store.is_there();
    if !is_kept() {
        return Ok(KeeperExit::Gone);
    }
    let pid = PidFile::write(&endpoint.store);
    on_serving();
    let mut waiters = Waiters::default();
    let (exit, mut turned_away) = loop {
        match next_event(&listener, &waiters, idle_exit, &own)? {
            Event::Connection(stream) => match serve(&stream, &mut store, &mut waiters, &is_kept) {
                Served::Answered => {}
                Served::Stale => break (KeeperExit::Stale, vec![stream]),
                Served::Lost => break (KeeperExit::Gone, vec![stream]),
            },
            Event::Gone => break (KeeperExit::Gone, Vec::new()),
            Event::HungUp(gone) => waiters.forget(&gone),
            Event::Deadline => waiters.expire(Instant::now(), &mut store),
            Event::Idle => {
                if store.has_open_work().unwrap_or(true) && server_alive() {
                    continue;
                }
                break (KeeperExit::Idle, Vec::new());
            }
        }
    };
    // Whoever hears that this keeper is leaving comes straight back, and must
    // not reach it again: the socket goes first, and the store is free before
    // anyone is told. Of the requests already queued, this build's are carried
    // out, or two versions in use at once would hardly get anything done. The
    // others get the same answer, unread by the store, so asking again is safe.
    // A store that is gone carries out nothing, and its waits go to the next
    // keeper. Those of two builds would only send each other's keeper away.
    drop(socket);
    let is_gone = exit == KeeperExit::Gone;
    let lives = (!is_gone).then_some(&mut store);
    turned_away.extend(finish_queued(&listener, lives, &is_kept));
    if is_gone {
        turned_away.extend(waiters.into_streams());
    }
    drop((listener, pid, store, lock));
    for stream in &turned_away {
        let _ = reply(stream, &stale());
    }
    Ok(exit)
}

/// Carry out what this build has waiting to be accepted, and return the
/// connections to turn away, each with its request read off: unread bytes would
/// make closing it drop the answer too. One whose request is not there in time
/// is turned away as well, for nothing was done for it.
fn finish_queued(
    listener: &UnixListener,
    mut store: Option<&mut Store>,
    is_kept: &impl Fn() -> bool,
) -> Vec<UnixStream> {
    if listener.set_nonblocking(true).is_err() {
        return Vec::new();
    }
    std::iter::from_fn(|| listener.accept().ok())
        .map(|(stream, _)| stream)
        .filter(|stream| stream.set_nonblocking(false).is_ok())
        .filter(|stream| {
            let read = read_within(stream, QUEUED_TIMEOUT);
            let Some(line) = read.ok().filter(|line| line.ends_with('\n')) else {
                return true;
            };
            let Some(store) = store.as_deref_mut() else {
                return true;
            };
            match decode(&line) {
                // A wait would have to be parked here.
                Decoded::Stale
                | Decoded::Request(Request::WaitMail(_) | Request::WaitLeasedMail { .. }) => true,
                Decoded::Request(request) => {
                    let response = handle(store, request);
                    if !is_kept() {
                        return true;
                    }
                    let _ = reply(stream, &response);
                    false
                }
                Decoded::Rejected(response) => {
                    let _ = reply(stream, &response);
                    false
                }
            }
        })
        .collect()
}

/// The answer of a keeper that carried out nothing and is leaving.
fn stale() -> Response {
    Response::Fault(Fault::Stale {
        keeper: BUILD.to_owned(),
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Served {
    Answered,
    /// From another build: this keeper leaves, and answers as it does.
    Stale,
    /// What it carried out went with a store that was deleted meanwhile.
    Lost,
}

/// Answer one connection, or park it when it waits for mail. A client that
/// hangs up or times out costs only its own request.
fn serve(
    stream: &UnixStream,
    store: &mut Store,
    waiters: &mut Waiters,
    is_kept: &impl Fn() -> bool,
) -> Served {
    let Ok(line) = read_request(stream) else {
        return Served::Answered;
    };
    let request = match decode(&line) {
        Decoded::Request(request) => request,
        Decoded::Stale => return Served::Stale,
        Decoded::Rejected(response) => {
            let _ = reply(stream, &response);
            return Served::Answered;
        }
    };
    match request {
        Request::WaitMail(wait) => waiters.admit(stream, wait, None, store),
        Request::WaitLeasedMail { wait, receipt } => {
            waiters.admit(stream, wait, Some(receipt), store);
        }
        request => {
            // A new message or a released take can leave mail to take.
            let wakes = matches!(
                request,
                Request::SendMail(_) | Request::ReleaseMail(_) | Request::SettleMail(_)
            );
            let response = handle(store, request);
            if !is_kept() {
                return Served::Lost;
            }
            let _ = reply(stream, &response);
            if wakes {
                waiters.wake(store);
            }
        }
    }
    Served::Answered
}

fn read_request(stream: &UnixStream) -> io::Result<String> {
    read_within(stream, IO_TIMEOUT)
}

fn read_within(stream: &UnixStream, timeout: Duration) -> io::Result<String> {
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new(stream.take(MAX_LINE)).read_line(&mut line)?;
    Ok(line)
}

/// Write one response line.
pub(super) fn reply(stream: &UnixStream, response: &Response) -> io::Result<()> {
    let mut line = serde_json::to_string(response).map_err(io::Error::other)?;
    line.push('\n');
    let mut writer = stream;
    writer.write_all(line.as_bytes())
}

/// Compatibility is decided from the envelope before interpreting a versioned
/// operation. An incompatible payload cannot prevent graceful retirement.
#[derive(serde::Deserialize)]
struct CompatibilityHeader {
    build: String,
}

/// A request line, read.
enum Decoded {
    Request(Request),
    /// The reply it gets instead.
    Rejected(Response),
    /// The caller is another build.
    Stale,
}

fn decode(line: &str) -> Decoded {
    // Ignore the payload only for this header pass. Decode the original bytes
    // afterward: materializing Value first would erase duplicate-field errors.
    let envelope = match serde_json::from_str::<CompatibilityHeader>(line) {
        Ok(envelope) => envelope,
        Err(err) => return bad_request(&err),
    };
    if envelope.build != BUILD {
        return Decoded::Stale;
    }
    match serde_json::from_str::<Envelope>(line) {
        Ok(envelope) => Decoded::Request(envelope.request),
        Err(err) => bad_request(&err),
    }
}

fn bad_request(err: &serde_json::Error) -> Decoded {
    Decoded::Rejected(Response::Fault(Fault::BadRequest {
        message: format!("unreadable request: {err}"),
        keeper: Some(BUILD.to_owned()),
    }))
}

/// Answer the first caller with the store's failure, or with the reason its
/// request cannot be read.
fn refuse(stream: &UnixStream, fault: Fault) {
    let response = match read_request(stream).map(|line| decode(&line)) {
        Ok(Decoded::Rejected(response)) => response,
        Ok(Decoded::Stale) => stale(),
        Ok(Decoded::Request(_)) | Err(_) => Response::Fault(fault),
    };
    let _ = reply(stream, &response);
}

fn handle(store: &mut Store, request: Request) -> Response {
    let result = match request {
        Request::Add(request) => store.add(request).map(Response::Applied),
        Request::List(filter) => store.list(&filter).map(Response::Objectives),
        Request::Show { alias } => store.show(&alias).map(Response::Objective),
        Request::Edit(request) => store.edit(request).map(Response::Applied),
        Request::Archive(request) => store.archive(request).map(Response::Applied),
        Request::Restore(request) => store.restore(request).map(Response::Applied),
        Request::RecordState(request) => store.record_state(request).map(Response::Applied),
        Request::RaiseSignal(request) => store.raise_signal(request).map(Response::Applied),
        Request::Signals { alias } => store.signals(&alias).map(Response::Signals),
        Request::PlanStart(request) => store.plan_start(&request).map(Response::StartPlan),
        Request::ReplayStart(request) => store.replay_start(&request).map(Response::StartReplay),
        Request::CommitStart(request) => store.commit_start(request).map(Response::StartApplied),
        Request::OpenRuns => store.open_runs().map(Response::OpenRuns),
        Request::LaunchQueued(request) => store.launch_queued(request).map(Response::StartApplied),
        Request::ReplayLaunch { operation_id } => store
            .replay_launch(&operation_id)
            .map(Response::StartReplay),
        Request::SendMail(request) => store.send_mail(&request).map(Response::Sent),
        Request::ReadMail(request) => store.read_mail(&request).map(Response::Mail),
        Request::AckMail(request) => store.ack_mail(&request).map(Response::Acked),
        Request::WaitMail(request) => store.take_mail(&request).map(Response::Mail),
        Request::WaitLeasedMail { wait, receipt } => store
            .take_mail_with_receipt(&wait, Some(receipt))
            .map(Response::Mail),
        Request::ReleaseMail(request) => store.release_mail(&request).map(Response::Released),
        Request::SettleMail(request) => store.settle_mail(&request).map(Response::Released),
        Request::TakeClaim(request) => store.take_claim(&request).map(Response::ClaimOutcome),
        Request::RenewClaim(request) => store.renew_claim(&request).map(Response::Claims),
        Request::ReleaseClaim(request) => store.release_claim(&request).map(Response::Released),
        Request::Claims(filter) => store.claims(&filter).map(Response::Claims),
    };
    result.unwrap_or_else(|err| Response::Fault(err.into()))
}

/// What woke the keeper.
enum Event {
    Connection(UnixStream),
    /// Parked waiters, by index, whose clients hung up.
    HungUp(Vec<usize>),
    /// A parked waiter's deadline passed.
    Deadline,
    /// `idle` passed with nothing parked and no connection.
    Idle,
    /// A file that it serves by is no longer its own.
    Gone,
}

/// Block until a connection, a parked client hanging up, the nearest
/// waiter deadline, one of `own` being gone, or, with nothing parked, `idle`.
fn next_event(
    listener: &UnixListener,
    waiters: &Waiters,
    idle: Duration,
    own: &[&Own],
) -> Result<Event, Error> {
    let until = waiters
        .next_deadline()
        .unwrap_or_else(|| Instant::now() + idle);
    loop {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(if waiters.is_empty() {
                Event::Idle
            } else {
                Event::Deadline
            });
        }
        let mut fds: Vec<PollFd<'_>> = std::iter::once(PollFd::new(listener, PollFlags::IN))
            .chain(
                waiters
                    .streams()
                    .map(|stream| PollFd::new(stream, PollFlags::IN)),
            )
            .collect();
        match rustix::event::poll(&mut fds, Some(&timespec(remaining.min(LOOKS_EVERY)))) {
            Ok(_) if !own.iter().all(|file| file.is_there()) => return Ok(Event::Gone),
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(err) => return Err(io::Error::from(err).into()),
        }
        let gone: Vec<usize> = fds[1..]
            .iter()
            .enumerate()
            .filter(|(_, fd)| !fd.revents().is_empty())
            .map(|(index, _)| index)
            .collect();
        if !gone.is_empty() {
            return Ok(Event::HungUp(gone));
        }
        match listener.accept() {
            Ok((stream, _)) => return Ok(Event::Connection(stream)),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) => {}
            Err(err) => return Err(err.into()),
        }
    }
}

pub(crate) fn timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(duration.subsec_nanos()),
    }
}

fn nonempty_parent(path: &Path) -> Option<&Path> {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
}

/// FNV-1a, 64-bit. Stable across builds, unlike the std hasher, so every
/// build names the same socket for the same store.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

    #[test]
    fn matching_version_duplicate_fields_are_rejected_before_dispatch() {
        let line = format!(
            r#"{{"build":"{BUILD}","request":{{"op":"list","repo":null,"archived":false,"archived":true}}}}"#
        );
        let Decoded::Rejected(response) = decode(&line) else {
            panic!("duplicate fields reached dispatch");
        };
        assert!(
            matches!(response, Response::Fault(Fault::BadRequest { keeper: Some(keeper), .. }) if keeper == BUILD)
        );
    }
}

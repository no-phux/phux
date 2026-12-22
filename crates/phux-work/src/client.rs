//! The work API every surface uses: the CLI, Lead, the board, MCP, and later
//! the desktop. A [`Client`] sends each call to the store's keeper and starts
//! one when none answers, or hands it to an [`Exchange`] that carries it to a
//! keeper on another host.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::error::Error;
use crate::id::Alias;
use crate::service::Endpoint;
use crate::start::{LaunchQueued, OpenRun, StartApplied, StartPlan, StartRequest};
use crate::store::{
    AddObjective, Applied, EditObjective, ListFilter, Objective, RaiseSignal, RevisionEdit, Signal,
    StateEdit,
};
use crate::wire::{BUILD, Envelope, Fault, MAX_LINE, Request, Response};

// Each call names the only reply it accepts, even when variants share a payload type.
macro_rules! reply {
    ($response:expr, $variant:ident) => {
        match $response {
            $crate::wire::Response::$variant(value) => Ok(value),
            other => Err($crate::client::unexpected(&other)),
        }
    };
}

mod coord;
mod lifeline;
use lifeline::{Patience, await_reply};

#[cfg(feature = "decision-inbox")]
impl Client {
    /// Invoke a local decision method with its v1 parameter object, as `actor`.
    ///
    /// # Errors
    /// Returns keeper, validation or revision errors without retrying effects.
    pub fn decision(
        &self,
        actor: &str,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, Error> {
        reply!(
            self.call(Request::Decision {
                actor: actor.to_owned(),
                method: method.to_owned(),
                params,
            })?,
            Decision
        )
    }
}

/// How long a call waits for a keeper to start answering.
const CONNECT_BUDGET: Duration = Duration::from_secs(2);
/// How long a call keeps asking while keepers of another build turn it away. A
/// keeper that says so has done nothing, so asking again is always safe, and
/// two phux versions in use at once take turns with the store.
const OTHER_BUILD_BUDGET: Duration = Duration::from_secs(10);
const PAUSE_START: Duration = Duration::from_millis(5);
const PAUSE_CAP: Duration = Duration::from_millis(100);
/// Keepers one call may start: the first, and more if that one lost a race with
/// a keeper still releasing the store. Counted anew after a keeper of another
/// build, which takes this build's place.
const MAX_SPAWNS: u32 = 3;
/// How long a call waits for the keeper's reply once connected.
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// How to start a keeper when none answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    /// Program to run.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Where the keeper's stderr goes. `None` discards it.
    pub log: Option<PathBuf>,
}

impl Launcher {
    fn spawn(&self) -> Result<Child, Error> {
        let stderr = match &self.log {
            Some(path) => {
                let mut options = OpenOptions::new();
                options.create(true).append(true);
                {
                    use std::os::unix::fs::OpenOptionsExt as _;
                    options.mode(0o600);
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                Stdio::from(options.open(path)?)
            }
            None => Stdio::null(),
        };
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr);
        {
            // Its own process group, so the caller's Ctrl-C does not stop it.
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        command.spawn().map_err(|err| {
            Error::Keeper(format!("could not start {}: {err}", self.program.display()))
        })
    }
}

/// Carries one request line to a keeper on another host and brings back its
/// reply line, such as a satellite's link to its hub ([`crate::federation`]).
pub trait Exchange: std::fmt::Debug + Send + Sync {
    /// Send `line` and return the one reply line, waiting at most `reply`
    /// for it. Once `lifeline` (see [`Client::wait_mail_while`]) closes, give
    /// up so the far keeper takes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Keeper`] when the exchange breaks or `lifeline` closes first.
    fn exchange(
        &self,
        line: &str,
        reply: Duration,
        lifeline: Option<std::os::fd::BorrowedFd<'_>>,
    ) -> Result<String, Error>;
}

/// A connection-per-call client of one store's keeper.
#[derive(Debug, Clone)]
pub struct Client {
    route: Route,
}

#[derive(Debug, Clone)]
enum Route {
    Local(Local),
    Remote(Arc<dyn Exchange>),
}

/// This host's keeper, at its socket.
#[derive(Debug, Clone)]
struct Local {
    endpoint: Endpoint,
    launcher: Option<Launcher>,
}

impl Client {
    /// Talk to the keeper at `endpoint`, starting one with `launcher` when
    /// none answers. Without a launcher, a missing keeper is an error.
    #[must_use]
    pub const fn new(endpoint: Endpoint, launcher: Option<Launcher>) -> Self {
        Self {
            route: Route::Local(Local { endpoint, launcher }),
        }
    }

    /// Talk to a keeper on another host through `exchange`. That keeper is
    /// never started or replaced from here.
    #[must_use]
    pub fn remote(exchange: Arc<dyn Exchange>) -> Self {
        Self {
            route: Route::Remote(exchange),
        }
    }

    /// Whether calls go to another host's keeper.
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        matches!(self.route, Route::Remote(_))
    }

    /// Insert an objective. See [`crate::Store::add`].
    ///
    /// # Errors
    ///
    /// The store's errors, [`Error::Busy`] when no keeper answers in time,
    /// and [`Error::Keeper`] when the exchange breaks.
    pub fn add(&self, request: AddObjective) -> Result<Applied, Error> {
        reply!(self.call(Request::Add(request))?, Applied)
    }

    /// Objectives matching `filter`.
    pub fn list(&self, filter: ListFilter) -> Result<Vec<Objective>, Error> {
        reply!(self.call(Request::List(filter))?, Objectives)
    }

    /// One objective.
    pub fn show(&self, alias: Alias) -> Result<Objective, Error> {
        reply!(self.call(Request::Show { alias })?, Objective)
    }

    /// Change a title or description.
    pub fn edit(&self, request: EditObjective) -> Result<Applied, Error> {
        reply!(self.call(Request::Edit(request))?, Applied)
    }

    /// Archive an objective.
    pub fn archive(&self, request: RevisionEdit) -> Result<Applied, Error> {
        reply!(self.call(Request::Archive(request))?, Applied)
    }

    /// Restore an archived objective.
    pub fn restore(&self, request: RevisionEdit) -> Result<Applied, Error> {
        reply!(self.call(Request::Restore(request))?, Applied)
    }

    /// Write an objective's state.
    pub fn record_state(&self, request: StateEdit) -> Result<Applied, Error> {
        reply!(self.call(Request::RecordState(request))?, Applied)
    }

    /// Record a signal on an objective.
    pub fn raise_signal(&self, request: RaiseSignal) -> Result<Applied, Error> {
        reply!(self.call(Request::RaiseSignal(request))?, Applied)
    }

    /// An objective's signals.
    pub fn signals(&self, alias: Alias) -> Result<Vec<Signal>, Error> {
        reply!(self.call(Request::Signals { alias })?, Signals)
    }

    /// Whether `request` would launch or queue. Does not write.
    ///
    /// # Errors
    ///
    /// As [`Client::add`], plus the start refusals.
    pub fn plan_start(&self, request: &StartRequest) -> Result<StartPlan, Error> {
        reply!(self.call(Request::PlanStart(request.clone()))?, StartPlan)
    }

    /// The stored start when `request` repeats an admitted operation.
    pub fn replay_start(&self, request: &StartRequest) -> Result<Option<StartApplied>, Error> {
        reply!(
            self.call(Request::ReplayStart(request.clone()))?,
            StartReplay
        )
    }

    /// Insert the run and, when `request.launch` is set, its binding.
    ///
    /// # Errors
    ///
    /// As [`Client::add`], plus [`Error::AtCapacity`].
    pub fn commit_start(&self, request: StartRequest) -> Result<StartApplied, Error> {
        reply!(self.call(Request::CommitStart(request))?, StartApplied)
    }

    /// Live runs, oldest first.
    pub fn open_runs(&self) -> Result<Vec<OpenRun>, Error> {
        reply!(self.call(Request::OpenRuns)?, OpenRuns)
    }

    /// Admit a queued run. See [`crate::Store::launch_queued`].
    ///
    /// # Errors
    ///
    /// As [`Client::add`], plus [`Error::AtCapacity`].
    pub fn launch_queued(&self, request: LaunchQueued) -> Result<StartApplied, Error> {
        reply!(self.call(Request::LaunchQueued(request))?, StartApplied)
    }

    /// The stored promotion when `operation_id` was already admitted.
    pub fn replay_launch(
        &self,
        operation_id: crate::id::OperationId,
    ) -> Result<Option<StartApplied>, Error> {
        reply!(
            self.call(Request::ReplayLaunch { operation_id })?,
            StartReplay
        )
    }

    fn call(&self, request: Request) -> Result<Response, Error> {
        self.call_within(request, prompt())
    }

    /// One request, whose reply may take as long as `patience` allows.
    fn call_within(&self, request: Request, patience: Patience<'_>) -> Result<Response, Error> {
        let line = encode_request(request)?;
        match &self.route {
            Route::Local(local) => local.call_within(&line, patience),
            Route::Remote(remote) => {
                let reply = remote.exchange(&line, patience.reply, patience.lifeline)?;
                let response = serde_json::from_str(&reply)
                    .map_err(|err| Error::Keeper(format!("unreadable reply: {err}")))?;
                Ok(classify_reply(response)?)
            }
        }
    }
}

impl Local {
    /// A legacy parser can reject a new operation before checking compatibility.
    /// Probe it once with the stable, read-only v1 List shape. With a different
    /// compatibility stamp it retires before dispatching even that operation.
    /// Only an explicit Stale response, [`Failed::Stale`], permits replacement; compatible parser
    /// errors are returned unchanged and never retried as mutations.
    fn compatible_exchange(
        &self,
        stream: &UnixStream,
        line: &str,
        patience: Patience<'_>,
    ) -> Result<Response, Failed> {
        let response = exchange(stream, line, patience)?;
        let legacy_rejection = matches!(
            &response,
            Response::Fault(Fault::BadRequest { keeper: None, .. })
        );
        if !legacy_rejection {
            return classify_reply(response);
        }
        let probe = encode_request(Request::List(ListFilter {
            repo: None,
            archived: false,
        }))?;
        let probe_stream = UnixStream::connect(&self.endpoint.socket)
            .map_err(|err| Error::Keeper(format!("legacy compatibility probe: {err}")))?;
        match exchange(&probe_stream, &probe, prompt())? {
            stale @ Response::Fault(Fault::Stale { .. }) => classify_reply(stale),
            _ => classify_reply(response),
        }
    }

    /// Connect, and say which socket that was when it is certain.
    fn connect(&self) -> std::io::Result<(UnixStream, Option<SocketFile>)> {
        let path = &self.endpoint.socket;
        let before = SocketFile::at(path);
        let stream = UnixStream::connect(path)?;
        #[cfg(test)]
        compatibility_tests::connected(path);
        Ok((stream, before.filter(|_| before == SocketFile::at(path))))
    }

    fn start_if_needed(&self, keeper: &mut Option<Child>, spawns: &mut u32) -> Result<(), Error> {
        let launcher = self.launcher.as_ref().ok_or_else(|| {
            Error::Keeper(format!("no keeper at {}", self.endpoint.socket.display()))
        })?;
        // Only the exact Child we started is considered in-flight. This is not
        // an ownership check or a reason to kill another process.
        let starting = keeper
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
        if !starting && *spawns < MAX_SPAWNS {
            *keeper = Some(launcher.spawn()?);
            *spawns += 1;
        }
        Ok(())
    }

    fn call_within(&self, line: &str, patience: Patience<'_>) -> Result<Response, Error> {
        let started = Instant::now();
        let mut pause = PAUSE_START;
        let mut keeper: Option<Child> = None;
        let mut spawns = 0;
        // The build of the last keeper that turned this call away.
        let mut other_build = None;
        // The socket of the keeper that said it is leaving. Releases before
        // this one answered with it still open, so the next connection can
        // reach a keeper that will read nothing more.
        let mut leaving = None;
        loop {
            match self.connect() {
                // The keeper that is leaving, or the next one? Its silence would
                // mean a different thing, so ask neither and connect again.
                Ok((_, None)) if leaving.is_some() => {}
                Ok((stream, socket)) => {
                    match self.compatible_exchange(&stream, line, patience) {
                        Ok(response) => return Ok(response),
                        // That keeper exits after saying so; start this build's.
                        Err(Failed::Stale(build)) => {
                            other_build = Some(build);
                            keeper = None;
                            spawns = 0;
                            leaving = socket;
                        }
                        Err(Failed::Unanswered(_)) if socket.is_some() && socket == leaving => {}
                        Err(failed) => return Err(failed.into()),
                    }
                }
                // One keeper has just left. A caller that can start none waits for
                // whoever does.
                Err(err)
                    if socket_unavailable(&err)
                        && self.launcher.is_none()
                        && other_build.is_some() => {}
                Err(err) if socket_unavailable(&err) => {
                    self.start_if_needed(&mut keeper, &mut spawns)?;
                }
                Err(err) => {
                    return Err(Error::Keeper(format!(
                        "connect {}: {err}",
                        self.endpoint.socket.display()
                    )));
                }
            }
            let elapsed = started.elapsed();
            let budget = other_build
                .as_ref()
                .map_or(CONNECT_BUDGET, |_| OTHER_BUILD_BUDGET);
            if elapsed >= budget {
                return Err(other_build.map_or(Error::Busy, |keeper| Error::OtherBuild { keeper }));
            }
            std::thread::sleep(part_of(pause).min(budget.saturating_sub(elapsed)));
            pause = (pause * 2).min(PAUSE_CAP);
        }
    }
}

/// A random part of `pause`. Two callers of different builds that paused equally
/// long would stay in step and send each other's keeper away until both gave up.
fn part_of(pause: Duration) -> Duration {
    let mut random = [0; 4];
    match getrandom::fill(&mut random) {
        Ok(()) => pause.mul_f64(f64::from(u32::from_ne_bytes(random)) / f64::from(u32::MAX)),
        Err(_) => pause,
    }
}

/// One keeper's socket. The next keeper binds a new file at the same path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SocketFile {
    file: (u64, u64),
    created: (i64, i64),
}

impl SocketFile {
    fn at(path: &std::path::Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt as _;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some(Self {
            file: (meta.dev(), meta.ino()),
            // A file number is used again once it is free.
            created: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

/// Why an exchange gave no reply.
#[derive(Debug)]
enum Failed {
    /// The keeper closed the connection without one. It may have carried the
    /// request out, unless it is known to have stopped reading.
    Unanswered(Error),
    /// The keeper is this other build. It did nothing and is leaving.
    Stale(String),
    Other(Error),
}

impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

impl From<Failed> for Error {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Unanswered(error) | Failed::Other(error) => error,
            Failed::Stale(keeper) => Self::OtherBuild { keeper },
        }
    }
}

/// [`Failed::Stale`] is an explicit incompatibility acknowledgement, never a
/// missing reply.
fn classify_reply(response: Response) -> Result<Response, Failed> {
    match response {
        Response::Fault(Fault::Stale { keeper }) => Err(Failed::Stale(keeper)),
        Response::Fault(fault) => Err(Failed::Other(fault.into())),
        response => Ok(response),
    }
}

/// A transport condition only; the store lock still decides writer ownership.
fn socket_unavailable(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
    )
}

fn encode_request(request: Request) -> Result<String, Error> {
    let mut line = serde_json::to_string(&Envelope {
        build: BUILD.to_owned(),
        request,
    })?;
    line.push('\n');
    Ok(line)
}

/// The patience of an ordinary call: a reply within [`REPLY_TIMEOUT`].
const fn prompt() -> Patience<'static> {
    Patience {
        reply: REPLY_TIMEOUT,
        lifeline: None,
    }
}

fn exchange(stream: &UnixStream, line: &str, patience: Patience<'_>) -> Result<Response, Failed> {
    let broken = |err: std::io::Error| {
        let closed = matches!(
            err.kind(),
            std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::NotConnected
        );
        let error = Error::Keeper(format!("exchange failed: {err}"));
        if closed {
            Failed::Unanswered(error)
        } else {
            Failed::Other(error)
        }
    };
    // macOS refuses a timeout once the keeper has closed its end. Nothing blocks
    // then either.
    let or_closed = |set: std::io::Result<()>| match set {
        Err(err) if err.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error()) => Ok(()),
        set => set,
    };
    or_closed(stream.set_read_timeout(Some(patience.reply))).map_err(broken)?;
    or_closed(stream.set_write_timeout(Some(REPLY_TIMEOUT))).map_err(broken)?;
    let mut writer = stream;
    // A leaving keeper may have answered before this was sent, and closed.
    let unsent = match writer.write_all(line.as_bytes()).map_err(broken) {
        Err(Failed::Unanswered(error)) => Some(error),
        sent => sent.map(|()| None)?,
    };
    await_reply(stream, patience)?;
    let mut reply = String::new();
    let read = BufReader::new(stream.take(MAX_LINE)).read_line(&mut reply);
    if let Some(error) = unsent.filter(|_| reply.is_empty()) {
        return Err(Failed::Unanswered(error));
    }
    read.map_err(broken)?;
    if reply.is_empty() {
        let error = Error::Keeper("keeper closed the connection".to_owned());
        return Err(Failed::Unanswered(error));
    }
    serde_json::from_str(&reply)
        .map_err(|err| Error::Keeper(format!("unreadable reply: {err}")).into())
}

fn unexpected(response: &Response) -> Error {
    Error::Keeper(format!("unexpected reply: {response:?}"))
}

#[cfg(test)]
mod compatibility_tests;

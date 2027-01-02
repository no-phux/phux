//! The program: what it is given, and its end.

use std::ffi::OsString;
use std::fmt::Display;
use std::io::{self, Write as _};
use std::net::SocketAddr;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::dial::NoServer;
use phux_config::machine_policy::MachinePolicy;
use rustix::net::sockopt;
use rustix::net::{AddressFamily, SocketType};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};

use super::{Around, Ended, Seen, keep, serve};
use crate::hub::SatelliteSource;
use crate::pipe::{Found, carry, is_old, sign_in};
use crate::policy::PolicyEngine;
use crate::runtime::ServerEnv;
use crate::runtime::listeners::listening::Listening;
use crate::runtime::listeners::{ComesFirst, looked_for};

/// It is the server's build or it is of no use.
const BUILD: &str = env!("CARGO_PKG_VERSION");

/// What `phuxd` starts it with.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Asked {
    /// The server's own socket.
    pub(super) socket: PathBuf,
    pub(super) listen: Option<SocketAddr>,
    pub(super) quic: Option<SocketAddr>,
    pub(super) connect: Option<String>,
    /// The program `phux`, which keeps the mail and claims of this computer.
    pub(super) phux: Option<PathBuf>,
    /// The server goes on after an upgrade.
    pub(super) resumes: bool,
}

impl Asked {
    pub(super) fn of(words: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut asked = Self::default();
        let mut words = words.into_iter();
        while let Some(word) = words.next() {
            let name = word.to_string_lossy().into_owned();
            let mut value = || {
                words
                    .next()
                    .ok_or_else(|| format!("`{name}` needs a value"))
            };
            match name.as_str() {
                "--socket" => asked.socket = value()?.into(),
                "--listen" => asked.listen = Some(address(&name, value()?)?),
                "--quic" => asked.quic = Some(address(&name, value()?)?),
                "--connect" => asked.connect = Some(text(&name, value()?)?),
                "--phux" => asked.phux = Some(value()?.into()),
                "--resume" => asked.resumes = true,
                _ => return Err(format!("`{name}` is not known")),
            }
        }
        if asked.socket.as_os_str().is_empty() {
            return Err("there is no `--socket`".to_owned());
        }
        Ok(asked)
    }
}

fn text(name: &str, value: OsString) -> Result<String, String> {
    value
        .into_string()
        .map_err(|_| format!("the value of `{name}` is no text"))
}

fn address(name: &str, value: OsString) -> Result<SocketAddr, String> {
    let value = text(name, value)?;
    value
        .parse()
        .map_err(|_| format!("`{name} {value}` is no address"))
}

/// Be the edge of the server that started this process, with what it was given
/// behind the program's name.
///
/// With `--check` in front of that it only says why it could not be. With
/// `--log DIR` it keeps the audit log there instead. With `pipe HOST` it is
/// the way of one program to another computer, and `sign-in HOST` only opens that.
/// `is-old HOST` says by its exit code whether a 1.x server answers there, and
/// `reads FILE` why no edge would start with those settings.
pub fn main(words: impl IntoIterator<Item = OsString>) -> ExitCode {
    let work = match Work::of(words) {
        Ok(work) => work,
        Err(why) => {
            complain(&format!("phux-edge: {why}"));
            return ExitCode::from(2);
        }
    };
    hide();
    match work {
        Work::Edge(asked, sockets) => is_the_edge(asked, sockets),
        Work::Check(asked) => does(async { listening(&asked).map(drop) }),
        Work::Log(dir, words) => keeps_the_log(&dir, words),
        Work::Pipe(host, no_server, near) => {
            does(async { carry(&host, near.into(), no_server).await })
        }
        Work::SignIn(host) => does(async { sign_in(&host).await }),
        Work::IsOld(host) => says_if_old(&host),
        Work::Reads(file) => reads(&file),
    }
}

/// `1` and `2` are for what could not be asked, as with every failure.
fn says_if_old(host: &str) -> ExitCode {
    let mut code = ExitCode::SUCCESS;
    let asked = does(async {
        code = match is_old(host).await? {
            Found::Old => ExitCode::SUCCESS,
            Found::Nobody => ExitCode::from(3),
            Found::NotOld => ExitCode::from(4),
        };
        Ok::<_, String>(())
    });
    if asked == ExitCode::SUCCESS {
        code
    } else {
        asked
    }
}

/// `phux config check` asks this, as a server starts with an edge.
fn reads(file: &Path) -> ExitCode {
    match phux_config::loader::load_from(file) {
        Ok(_) => ExitCode::SUCCESS,
        Err(why) => {
            complain(&format!("phux-edge: {why}"));
            ExitCode::FAILURE
        }
    }
}

/// What this process is for.
enum Work {
    Edge(Asked, (OwnedFd, OwnedFd)),
    Check(Asked),
    Log(PathBuf, OwnedFd),
    Pipe(String, NoServer, OwnedFd),
    SignIn(String),
    IsOld(String),
    Reads(PathBuf),
}

impl Work {
    fn of(words: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut words = words.into_iter().peekable();
        let mut is = |word: &str| words.next_if(|next| next == word).is_some();
        if is("--check") {
            return Ok(Self::Check(Asked::of(words)?));
        }
        if is("--log") {
            let dir = one("`--log` needs a folder", words)?;
            return Ok(Self::Log(dir.into(), sockets(words_alone)?));
        }
        if is("pipe") {
            let no_server = if is("--start") {
                NoServer::Start
            } else {
                NoServer::Say
            };
            let host = one("`pipe` needs a computer", words)?;
            return Ok(Self::Pipe(
                text("pipe", host)?,
                no_server,
                sockets(words_alone)?,
            ));
        }
        if is("sign-in") {
            let host = one("`sign-in` needs a computer", words)?;
            return Ok(Self::SignIn(text("sign-in", host)?));
        }
        if is("is-old") {
            let host = one("`is-old` needs a computer", words)?;
            return Ok(Self::IsOld(text("is-old", host)?));
        }
        if is("reads") {
            return Ok(Self::Reads(one("`reads` needs a file", words)?.into()));
        }
        Ok(Self::Edge(Asked::of(words)?, sockets(words_and_hands)?))
    }
}

fn one(need: &str, mut words: impl Iterator<Item = OsString>) -> Result<OsString, String> {
    match (words.next(), words.next()) {
        (Some(word), None) if !word.is_empty() => Ok(word),
        _ => Err(format!("{need}, and nothing else")),
    }
}

/// Do it, and say on the terminal why not.
fn does<E: Display>(what: impl Future<Output = Result<(), E>>) -> ExitCode {
    let done = runtime()
        .map_err(|why| why.to_string())
        .and_then(|runtime| {
            let done = runtime.block_on(what).map_err(|why| why.to_string());
            // A name that is still looked up would hold it here.
            runtime.shutdown_background();
            done
        });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            complain(&format!("phux-edge: {why}"));
            ExitCode::FAILURE
        }
    }
}

/// Write down what happens, for as long as this is kept.
fn logs() -> impl Sized {
    let log = crate::telemetry::init_at_once()
        .inspect_err(|why| complain(&format!("phux-edge has no log: {why}")));
    crate::telemetry::install_server_panic_hook();
    log
}

fn is_the_edge(asked: Asked, sockets: (OwnedFd, OwnedFd)) -> ExitCode {
    let _log = logs();
    let _raised = crate::descriptors::raise_descriptor_limit();
    match run(asked, sockets) {
        Ok(Ended::Told(why)) => {
            tracing::info!(%why, "the edge ended");
            ExitCode::SUCCESS
        }
        // As it does when it is killed.
        Ok(Ended::Deaf(super::Deaf::Gone)) => {
            tracing::info!("the server is gone, and the edge with it");
            ExitCode::SUCCESS
        }
        Ok(why) => {
            tracing::error!(%why, "the edge ended");
            ExitCode::FAILURE
        }
        Err(why) => {
            tracing::error!(%why, "the edge can't start");
            ExitCode::FAILURE
        }
    }
}

fn keeps_the_log(dir: &Path, words: OwnedFd) -> ExitCode {
    let _log = logs();
    let kept = runtime().and_then(|runtime| {
        tokio::task::LocalSet::new().block_on(&runtime, async {
            // It ends with its server, and has to hear the last of it.
            outlives(&[
                SignalKind::interrupt(),
                SignalKind::hangup(),
                SignalKind::terminate(),
            ])?;
            // Here and not in the edge: a server can go on for long without that.
            tokio::task::spawn_local(crate::telemetry::run_log_rotation_task());
            keep(stream(words)?, dir, BUILD).await
        })
    });
    match kept {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            tracing::error!(%why, "the audit log can't be written");
            ExitCode::FAILURE
        }
    }
}

pub(super) fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// The socket that whoever started this left as its standard input, which nothing
/// that this process starts has.
///
/// # Errors
///
/// It is none, in words for a person.
pub fn near() -> Result<std::os::unix::net::UnixStream, String> {
    sockets(words_alone).map(Into::into)
}

/// What the environment has as `name`. It isn't there any more for what this
/// process starts, as ssh and what ssh is told to run.
///
/// Only for the beginning of a program, before it has a second thread.
#[expect(unsafe_code, reason = "no other thread reads the environment yet")]
#[must_use]
pub fn out_of_environment(name: &str) -> Option<String> {
    let value = std::env::var(name).ok();
    // SAFETY: this process has one thread.
    unsafe { std::env::remove_var(name) };
    value.filter(|value| !value.is_empty())
}

/// The secret that whoever started this left on descriptor 3, which nothing that
/// this process starts has.
///
/// Only for the beginning of a program, before it opens anything itself.
///
/// # Errors
///
/// There is none, or more than anybody means, in words for a person.
#[expect(unsafe_code, reason = "a descriptor by its number")]
pub fn handed() -> Result<String, String> {
    use std::io::Read as _;
    use std::os::fd::{BorrowedFd, FromRawFd as _};
    // SAFETY: it is only asked about, and this process has not opened one yet.
    let there = unsafe { BorrowedFd::borrow_raw(HANDED) };
    rustix::io::fcntl_getfd(there).map_err(|_| "there is nothing on descriptor 3".to_owned())?;
    // SAFETY: it is open, and nothing else here has it.
    let from = unsafe { std::fs::File::from_raw_fd(HANDED) };
    let mut secret = String::new();
    from.take(MOST_HANDED + 1)
        .read_to_string(&mut secret)
        .map_err(|why| format!("descriptor 3 can't be read: {why}"))?;
    if secret.len() as u64 > MOST_HANDED {
        return Err("what is on descriptor 3 is too long".to_owned());
    }
    Ok(secret.trim().to_owned())
}

const HANDED: std::os::fd::RawFd = 3;
const MOST_HANDED: u64 = 64 * 1024;

/// To whoever started this, as there is no log.
fn complain(why: &str) {
    drop(writeln!(io::stderr(), "{why}"));
}

fn words_alone() -> io::Result<OwnedFd> {
    taken(rustix::stdio::stdin())
}

fn words_and_hands() -> io::Result<(OwnedFd, OwnedFd)> {
    Ok((words_alone()?, taken(rustix::stdio::stdout())?))
}

fn sockets<T>(take: fn() -> io::Result<T>) -> Result<T, String> {
    given(take)
        .map_err(|why| format!("phux starts this program; by itself it can do nothing: {why}"))
}

/// What `take` takes, where no program that this one starts has it.
fn given<T>(take: fn() -> io::Result<T>) -> io::Result<T> {
    let sockets = take()?;
    let nothing = std::fs::File::options()
        .read(true)
        .write(true)
        .open("/dev/null")?;
    rustix::stdio::dup2_stdin(&nothing)?;
    rustix::stdio::dup2_stdout(&nothing)?;
    Ok(sockets)
}

fn taken(fd: impl AsFd) -> io::Result<OwnedFd> {
    let fd = fd.as_fd();
    let is_ours = sockopt::socket_type(fd)? == SocketType::STREAM
        && rustix::net::getsockname(fd)?.address_family() == AddressFamily::UNIX;
    if !is_ours {
        return Err(io::Error::other("it is no socket of this computer"));
    }
    Ok(rustix::io::fcntl_dupfd_cloexec(fd, 3)?)
}

/// Other programs of this user can't look into this one from now on, and it
/// leaves no memory behind when it falls.
#[cfg_attr(
    not(target_os = "linux"),
    expect(clippy::missing_const_for_fn, reason = "only Linux has it")
)]
pub fn hide() {
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{DumpableBehavior, set_dumpable_behavior};
        // It can't fail with a value that is known.
        let _ = set_dumpable_behavior(DumpableBehavior::NotDumpable);
    }
}

/// Who is let in, and where, as the settings, the environment and the records
/// say. A server that could let in nobody, or somebody it must not, is not
/// started, so this is asked before there is one.
fn listening(asked: &Asked) -> Result<(Arc<dyn PolicyEngine>, Listening), String> {
    let policy = MachinePolicy::read();
    let mut theirs = phux_config::loader::load().map_err(|why| why.to_string())?;
    let listen = crate::asked::listens(
        &policy,
        &mut theirs,
        [asked.listen, asked.quic],
        asked.connect.clone(),
        asked.resumes,
    )?;
    Listening::of(listen, asked.resumes).map_err(|why| why.to_string())
}

fn run(asked: Asked, (words, hands): (OwnedFd, OwnedFd)) -> Result<Ended, String> {
    let seen = Seen::begins();
    let listening = listening(&asked)?;
    let runtime = runtime().map_err(|why| why.to_string())?;
    let socket = asked.socket;
    let around = around(&socket, asked.phux)?;
    let comes_first = Box::new(move || -> ComesFirst {
        let socket = socket.clone();
        Box::new(move || looked_for(&socket))
    });
    tokio::task::LocalSet::new()
        .block_on(&runtime, async {
            outlives(&[SignalKind::interrupt(), SignalKind::hangup()])?;
            reaps()?;
            let sockets = (stream(words)?, stream(hands)?);
            Ok(serve(sockets, BUILD, listening, &seen, comes_first, around).await)
        })
        .map_err(|why: io::Error| why.to_string())
}

pub(super) fn around(socket: &Path, phux: Option<PathBuf>) -> Result<Around, String> {
    if phux.is_none() {
        tracing::warn!("joined computers have no mail or claims here: there is no `--phux`");
    }
    Ok(Around {
        socket: socket.to_owned(),
        dir: crate::place::dir_of(socket).map_err(|why| why.to_string())?,
        linked: SatelliteSource::of_the_config(),
        uplinks: Some(crate::asked::uplink_source()),
        ssh: ServerEnv::from_process().ssh_program(),
        work_store: phux.map(crate::asked::work_store),
    })
}

fn stream(fd: OwnedFd) -> io::Result<UnixStream> {
    rustix::io::ioctl_fionbio(&fd, true)?;
    UnixStream::from_std(fd.into())
}

/// tokio waits for a child that was dropped only once something wakes it, and hears
/// of ended children only after that. So that one stayed for as long as the edge had
/// nothing to do. This lets each child that ends wake it.
pub(super) fn reaps() -> io::Result<()> {
    outlives(&[SignalKind::child()])
}

/// A terminal sends that to the server too, which then says when to end. What
/// this process starts gets it as always.
fn outlives(kinds: &[SignalKind]) -> io::Result<()> {
    for kind in kinds {
        let mut comes = signal(*kind)?;
        tokio::task::spawn_local(async move { while comes.recv().await.is_some() {} });
    }
    Ok(())
}

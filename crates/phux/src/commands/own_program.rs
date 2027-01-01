//! A 1.x server that still runs. This phux speaks only 2.0, so whoever names
//! that server is answered by the program the server runs itself, for as long
//! as it runs. Only the system says which one that is, never the server.
//!
//! On a Mac an update may have removed or replaced that program. Then another
//! one that phux keeps answers, if it reaches the server.

use std::ffi::{OsStr, OsString};
#[cfg(target_os = "linux")]
use std::fs::File;
use std::fs::Metadata;
use std::io;
#[cfg(target_os = "linux")]
use std::io::{Seek as _, Write as _};
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::{CommandExt as _, parent_id};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode, Stdio};
pub(crate) use std::sync::mpsc::RecvTimeoutError as TimeUp;
#[cfg(any(test, not(target_os = "linux")))]
use std::time::{Duration, Instant};

use phux_client::blocks::Runs;
use phux_config::instance::without_deleted_suffix;
use phux_config::socket::{
    CREATOR_SERVER_ENV, LINE_ONE_SOCKET, TERMINAL_SERVER_ENV, default_socket_path,
};

use super::attach::far::is_way;
use super::diagnostics::server_pid;
use super::json_err::{Refusal, codes};
use super::server::stop;
use super::{Command, ServerAction, ServerArgs, socketless_verb, verb_remote};
use crate::exit_codes::EXIT_FAILURE;

/// Names the process that handed over: the program became it (`is-PID`) or was
/// started by it (`of-PID`). Not named `PHUX_`: 1.x warns of such names when it
/// does not know them.
const HANDED_BY: &str = "_PHUX_HANDED_BY";

/// The command that brings back the last phux 1.x, from any channel. The numbered releases have 2.0.
macro_rules! back_to_one {
    () => {
        "phux update --channel stable --version v0.194.0"
    };
}
pub(crate) use back_to_one;

/// For a person whose 1.x server no program here reaches.
pub(crate) const FAR_WAY: &str = concat!(
    "`",
    back_to_one!(),
    "` brings back a phux that reaches it, and ends nothing; `phux update` comes back here"
);

/// Whether a command that names the 1.x server on `socket` gets there.
pub(crate) fn reaches(socket: &Path) -> bool {
    server_pid(socket).is_some_and(|pid| kept_by(socket, pid).is_ok())
}

/// What an update has to leave for the 1.x server beside `socket`, whose own
/// program is gone: the one that answers in its place. A server at a place of
/// its own has to do without.
///
/// # Errors
///
/// Nobody can tell whether there is one: the search took too long.
pub(crate) fn stand_in(socket: &Path) -> Result<Option<PathBuf>, TimeUp> {
    let socket = socket.with_file_name(LINE_ONE_SOCKET);
    match server_pid(&socket).map(Kept::of) {
        Some(Err(No::Program(_))) => Ok(Kept::another(&socket)?.map(|kept| kept.path())),
        _ => Ok(None),
    }
}

/// Answer `command` with the program of the 1.x server on `socket`. `None`
/// when none of this user listens there, or when no server is asked.
pub(crate) fn run(command: Option<&Command>, socket: Option<&Path>) -> Option<ExitCode> {
    let named = Named::by(&crate::argv::argv()[1..]);
    if named.a_computer || command.is_some_and(is_ours) {
        return None;
    }
    // A command that is none here takes whatever follows it as its own.
    let socket = socket.or(named.socket.as_deref());
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    if is_way(&socket) {
        return None;
    }
    // Of a process of this user alone.
    let Runs::Other(pid) = Runs::at(&socket) else {
        return None;
    };
    let refuse = |why: No| Some(refusal(&socket, pid, &why).emit(crate::json_output_requested()));
    let kept = match kept_by(&socket, pid) {
        Ok(kept) => kept,
        Err(No::OldAtAll) if matches!(command, Some(Command::Mcp(_))) => {
            return refuse(No::ToolsAnyMore);
        }
        Err(why) => return refuse(why),
    };
    if crate::argv_stdin::is_on_stdin() && !kept.asks_here() {
        return refuse(No::WayForTools);
    }
    let mut program = Process::new(kept.path());
    program.arg0("phux");
    if !is_in_a_pane_of(&socket) {
        // Its panes have the same numbers.
        for name in PANE {
            program.env_remove(name);
        }
    }
    // 1.x warns of them, as it does not know them.
    program.env_remove(TERMINAL_SERVER_ENV);
    program.env_remove(CREATOR_SERVER_ENV);
    // From `packaging/phux-mcp`, which may come after that program again.
    program.env_remove("PHUX_MCP_PID");
    program.env("PHUX_SOCKET", &socket);
    if let Some(Command::Server(ServerArgs {
        action: Some(ServerAction::Stop { yes, json }),
        ..
    })) = command
    {
        return Some(stop::with(&socket, *yes, json.json, || ends(program)));
    }
    Some(does_not_start(&becomes(program)))
}

/// [`run`] for words that this phux can't read, and 1.x may.
pub(crate) fn run_unread(words: &[OsString]) -> Option<ExitCode> {
    let verb = Named::by(words).verb;
    if verb.is_some_and(|verb| OURS.contains(&verb.as_str())) {
        return None;
    }
    run(None, None)
}

/// What a command line names, as far as anyone can tell who does not know its
/// command.
#[derive(Debug, Default, PartialEq, Eq)]
struct Named {
    verb: Option<String>,
    socket: Option<PathBuf>,
    /// Another one, by `--remote`.
    a_computer: bool,
}

impl Named {
    fn by(words: &[OsString]) -> Self {
        let mut named = Self::default();
        let mut words = words.iter().take_while(|word| *word != "--");
        while let Some(word) = words.next() {
            let text = word.to_string_lossy();
            if text == "--socket" {
                named.socket = words.next().map(PathBuf::from);
            } else if let Some(path) = text.strip_prefix("--socket=") {
                named.socket = Some(PathBuf::from(path));
            } else if text == "--color" {
                words.next();
            } else if text == "--remote" || text.starts_with("--remote=") {
                named.a_computer = true;
            } else if named.verb.is_none() && !text.starts_with('-') {
                named.verb = Some(text.into_owned());
            }
        }
        named
    }
}

/// What is this program's own, whichever server is named: another version, the
/// files it reads itself, another computer, and starting a server.
fn is_ours(command: &Command) -> bool {
    let is_kept_up = |args: &ServerArgs| !matches!(args.action, Some(ServerAction::Stop { .. }));
    // The tools speak to the server of the pane, though they take no socket.
    if let Command::Mcp(tools) = command {
        return !tools.args.is_empty();
    }
    socketless_verb(command).is_some()
        || verb_remote(command).is_some()
        || matches!(command, Command::Server(args) if is_kept_up(args))
        || matches!(
            command,
            Command::Update(_)
                | Command::Upgrade(_)
                | Command::Channel(_)
                | Command::Service(_)
                | Command::Creator(_)
                | Command::PreviewUpgrade(_)
                | Command::Theme(_)
                | Command::Omarchy(_)
                | Command::StdioBridge(_)
                | Command::HostPipe(_)
                | Command::AgentPipe(_)
                | Command::TargetPipe(_)
                | Command::Bootstrap(_)
                | Command::Pair(_)
                | Command::Relay(_)
        )
}

/// The commands of which [`is_ours`] keeps some form here, by name.
const OURS: &[&str] = &[
    "agent-pipe",
    "audit",
    "bootstrap",
    "channel",
    "claim",
    "completion",
    "config",
    "creator",
    "gen-reference-docs",
    "host",
    "host-pipe",
    "keeper",
    "logs",
    "lua",
    "mail",
    "man",
    "omarchy",
    "pair",
    "plugin",
    "policy",
    "preview-upgrade",
    "project",
    "relay",
    "report",
    "runtime-info",
    "server",
    "service",
    "skill",
    "stdio-bridge",
    "target-pipe",
    "terminfo",
    "theme",
    "update",
    "upgrade",
    "workload",
];

/// What tells a program in which pane it runs.
const PANE: [&str; 4] = [
    "PHUX_TERMINAL_ID",
    "PHUX_PANE",
    "PHUX_SESSION",
    "PHUX_WINDOW",
];

/// Whether the pane that this may run in is one of the server on `socket`.
fn is_in_a_pane_of(socket: &Path) -> bool {
    let file = |path: &Path| std::fs::metadata(path).map(|file| (file.dev(), file.ino()));
    let of = std::env::var_os(TERMINAL_SERVER_ENV);
    // A pane of 1.x has only the other one.
    let of = of.or_else(|| std::env::var_os("PHUX_SOCKET"));
    let of = of.map(PathBuf::from).and_then(|of| file(&of).ok());
    of.is_some() && of == file(socket).ok()
}

/// Why nothing is handed over.
enum No {
    /// The version it was, when it is known that it was a phux.
    Program(Option<String>),
    /// This phux was started as the program of a 1.x server, and is none.
    OldAtAll,
    /// It has `phux mcp` in another file, which an update has replaced.
    ToolsAnyMore,
    /// Words came on standard input, which no released 1.x reads there.
    WayForTools,
    /// It ended just now.
    ServerAnyMore,
}

fn refusal(socket: &Path, pid: i32, why: &No) -> Refusal {
    let at = format!("at {} (pid {pid})", socket.display());
    let mut remedy = concat!(
        "this phux speaks only 2.0; for a 1.x server, `",
        back_to_one!(),
        "` brings back a phux that speaks it, and ends nothing"
    );
    let message = match why {
        No::Program(None) => format!("something that is not phux 2.0 answers {at}"),
        No::Program(Some(version)) => {
            remedy = FAR_WAY;
            format!(
                "a phux 1.x server runs {at} and goes on, with all that is in it, but its version \
                 ({version}) is gone from this computer"
            )
        }
        No::OldAtAll => {
            format!("something that is not phux 2.0 answers {at}, and its program is not phux 1.x")
        }
        No::ToolsAnyMore => {
            remedy = "phux's commands still work there, in a shell too; for the tools, start the \
                      agent in a pane of phux 2.0";
            format!("the tools of the phux 1.x server {at} went with the update")
        }
        No::WayForTools => {
            remedy = "start `phux mcp` again in a pane of that server, or run the command in \
                      a shell";
            format!("a phux 1.x server runs {at}, and these tools do not reach it")
        }
        No::ServerAnyMore => format!("the server {at} has just ended"),
    };
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_FAILURE)
}

/// The program of the server `pid`, which listens on `socket`.
fn kept_by(socket: &Path, pid: i32) -> Result<Kept, No> {
    let is = format!("is-{}", std::process::id());
    let of = format!("of-{}", parent_id());
    if std::env::var(HANDED_BY).is_ok_and(|by| by == is || by == of) {
        return Err(No::OldAtAll);
    }
    let kept = match Kept::of(pid) {
        Err(No::Program(version)) => {
            let another = Kept::another(socket).ok().flatten();
            another.ok_or(No::Program(version))?
        }
        kept => kept?,
    };
    // Its number may have become another's before the program was open.
    if server_pid(socket) != Some(pid) {
        return Err(No::ServerAnyMore);
    }
    Ok(kept)
}

/// The program that a process runs: a phux, of this user or the system, and
/// not this one.
struct Kept {
    /// That very file, open, so that nothing takes its place before it runs.
    #[cfg(target_os = "linux")]
    file: File,
    #[cfg(not(target_os = "linux"))]
    path: PathBuf,
}

#[cfg(target_os = "linux")]
impl Kept {
    /// The system still has the file after an update replaced it.
    fn of(pid: i32) -> Result<Self, No> {
        let gone = |_: io::Error| No::Program(None);
        let file = File::open(format!("/proc/{pid}/exe")).map_err(gone)?;
        let about = file.metadata().map_err(gone)?;
        let kept = Self { file };
        let named = std::fs::read_link(kept.path()).map_err(gone)?;
        (is_phux(&named) && is_trusted(&about))
            .then_some(kept)
            .ok_or(No::Program(None))
    }

    /// Never asked for: the server's own is always there.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same interface as on macOS, where the search can time out"
    )]
    const fn another(_socket: &Path) -> Result<Option<Self>, TimeUp> {
        Ok(None)
    }

    fn path(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.file.as_raw_fd()))
    }

    /// Whether this very program started the process: its `phux mcp` runs the
    /// `phux` that is installed, and tells it the words in its own way.
    fn asks_here(&self) -> bool {
        let is = |kept: &Self| kept.file.metadata().map(|file| (file.dev(), file.ino()));
        i32::try_from(parent_id())
            .ok()
            .and_then(|parent| Self::of(parent).ok())
            .and_then(|parent| Some(is(&parent).ok()? == is(self).ok()?))
            .unwrap_or_default()
    }
}

#[cfg(not(target_os = "linux"))]
impl Kept {
    /// Only a path leads to it here, so it has to be in a version that phux
    /// keeps: what is at any other path by now may be something else.
    fn of(pid: i32) -> Result<Self, No> {
        let path = phux_resource::proc_query::process_executable(pid).ok_or(No::Program(None))?;
        let version = phux_config::server_bundle::root()
            .and_then(|root| super::update::server_bundle::version_of(&root, &path))
            .map(|version| version.to_string_lossy().into_owned());
        let is_kept = version.is_some()
            && is_phux(&path)
            && std::fs::symlink_metadata(&path).is_ok_and(|about| is_trusted(&about));
        is_kept.then_some(Self { path }).ok_or(No::Program(version))
    }

    /// One that answers for the server on `socket` when its own is gone.
    fn another(socket: &Path) -> Result<Option<Self>, TimeUp> {
        let Some(root) = phux_config::server_bundle::root() else {
            return Ok(None);
        };
        let until = Instant::now() + SEARCHES_WITHIN;
        let path = newest_of(&root, |program| lists(program, socket, until))?;
        Ok(path.map(|path| Self { path }))
    }

    fn path(&self) -> PathBuf {
        self.path.clone()
    }

    /// Here it runs the `phux` beside it, which is of its own version.
    #[expect(clippy::unused_self, reason = "as on Linux")]
    const fn asks_here(&self) -> bool {
        false
    }
}

/// Where the program is in a version that phux keeps.
#[cfg(any(test, not(target_os = "linux")))]
const PROGRAM: &str = "phux Server.app/Contents/MacOS/phux";

/// The newest program that phux keeps under `root` and that `is_right`.
#[cfg(any(test, not(target_os = "linux")))]
fn newest_of(
    root: &Path,
    is_right: impl Fn(&Path) -> Result<bool, TimeUp>,
) -> Result<Option<PathBuf>, TimeUp> {
    // The system names a program without the links on the way to it.
    let versions = root.join("Versions").canonicalize();
    let Ok(versions) = versions.and_then(std::fs::read_dir) else {
        return Ok(None);
    };
    let mut programs: Vec<_> = versions
        .flatten()
        .filter(|version| version.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|version| version.path().join(PROGRAM))
        .filter_map(|program| {
            let about = std::fs::symlink_metadata(&program).ok()?;
            let made = about.modified().ok()?;
            is_trusted(&about).then_some((made, program))
        })
        .collect();
    programs.sort();
    for (_, program) in programs.into_iter().rev() {
        if is_right(&program)? {
            return Ok(Some(program));
        }
    }
    Ok(None)
}

/// How long the search for one may take, however many there are: a server that
/// hangs must not hold up an update.
#[cfg(any(test, not(target_os = "linux")))]
const SEARCHES_WITHIN: Duration = Duration::from_secs(5);

/// Whether `program` starts and reaches the server on `socket`, if that is known
/// in time. A phux 2.0 says no, by [`HANDED_BY`].
#[cfg(any(test, not(target_os = "linux")))]
fn lists(program: &Path, socket: &Path, until: Instant) -> Result<bool, TimeUp> {
    let started = Process::new(program)
        .arg("ls")
        .env("PHUX_SOCKET", socket)
        .env(HANDED_BY, format!("of-{}", std::process::id()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut lists) = started else {
        return Ok(false);
    };
    let (ends, ended) = std::sync::mpsc::channel();
    let said = lists.stdout.take();
    // It has said all when it ends.
    std::thread::spawn(move || {
        let all = said.map(|mut said| io::copy(&mut said, &mut io::sink()));
        ends.send(all.is_some_and(|all| all.is_ok()))
    });
    let ended = ended.recv_timeout(until.saturating_duration_since(Instant::now()));
    if ended != Ok(true) {
        // It fails only for one that has ended.
        let _ = lists.kill();
    }
    let status = lists.wait();
    Ok(ended? && status.is_ok_and(|status| status.success()))
}

/// Whoever names the socket of something else must not start that.
fn is_phux(path: &Path) -> bool {
    without_deleted_suffix(path).file_name() == Some(OsStr::new("phux"))
}

fn is_trusted(about: &Metadata) -> bool {
    let is_this = std::env::current_exe()
        .and_then(std::fs::metadata)
        .is_ok_and(|this| (this.dev(), this.ino()) == (about.dev(), about.ino()));
    let user = rustix::process::getuid().as_raw();
    about.is_file() && !is_this && (about.uid() == user || about.uid() == 0)
}

/// Become `program` with the words of this one, and what follows them on
/// standard input. Answers only when that fails.
fn becomes(mut program: Process) -> io::Error {
    let by = format!("is-{}", std::process::id());
    program.env(HANDED_BY, by);
    if !crate::argv_stdin::is_on_stdin() {
        return program.args(&crate::argv::argv()[1..]).exec();
    }
    match all_on_stdin() {
        Ok(all) => program.arg(phux_mcp::words::ON_STDIN).stdin(all).exec(),
        Err(failed) => failed,
    }
}

/// The words as they came, and the rest. `phux mcp` closes it after that, and
/// may stop the program that it started: that has to be this process.
#[cfg(target_os = "linux")]
fn all_on_stdin() -> io::Result<File> {
    let words: Vec<_> = crate::argv::argv()[1..]
        .iter()
        .map(|word| word.to_string_lossy())
        .collect();
    let mut all = File::from(rustix::fs::memfd_create(
        "phux-words",
        rustix::fs::MemfdFlags::CLOEXEC,
    )?);
    all.write_all(&serde_json::to_vec(&words)?)?;
    all.write_all(b"\n")?;
    io::copy(&mut io::stdin().lock(), &mut all)?;
    all.rewind()?;
    Ok(all)
}

/// Never asked for: see `Kept::asks_here`.
#[cfg(not(target_os = "linux"))]
fn all_on_stdin() -> io::Result<Stdio> {
    Err(io::ErrorKind::Unsupported.into())
}

/// `phux server stop`, which released versions of 1.x have by another name.
fn ends(mut program: Process) -> ExitCode {
    let ended = program
        .args(["kill", "--server"])
        .env(HANDED_BY, format!("of-{}", std::process::id()))
        .stdin(Stdio::null())
        .output();
    match ended {
        Ok(ended) if ended.status.success() => {
            ok!("server stopped");
            ExitCode::SUCCESS
        }
        Ok(ended) => {
            let why = String::from_utf8_lossy(&ended.stderr);
            error!("the phux 1.x server was not stopped: {}", why.trim_end());
            ExitCode::FAILURE
        }
        Err(failed) => does_not_start(&failed),
    }
}

fn does_not_start(failed: &io::Error) -> ExitCode {
    error!("the program of the phux 1.x server does not start: {failed}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests;

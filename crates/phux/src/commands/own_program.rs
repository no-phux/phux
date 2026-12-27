//! A 1.x server that still runs. This phux speaks only 2.0, so whoever names
//! that server is answered by the program the server runs itself, for as long
//! as it runs. Only the system says which one that is, never the server.

use std::ffi::{OsStr, OsString};
#[cfg(target_os = "linux")]
use std::fs::File;
use std::fs::Metadata;
use std::io::{self, Write as _};
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::{CommandExt as _, parent_id};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, ExitCode, Stdio};

use phux_config::instance::without_deleted_suffix;
use phux_config::socket::{default_socket_path, is_line_two};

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

/// Answer `command` with the program of the 1.x server on `socket`. `None`
/// when none of this user listens there, or when no server is asked.
pub(crate) fn run(command: Option<&Command>, socket: Option<&Path>) -> Option<ExitCode> {
    if command.is_some_and(is_ours) {
        return None;
    }
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    if is_line_two(&socket) || is_way(&socket) {
        return None;
    }
    // Of a process of this user alone, and before a byte is read from it.
    let pid = server_pid(&socket)?;
    let kept = match kept_by(&socket, pid) {
        Ok(kept) => kept,
        Err(why) => return Some(refusal(&socket, pid, why).emit(crate::json_output_requested())),
    };
    let mut program = Process::new(kept.path());
    program.arg0("phux");
    if !is_in_a_pane_of(&socket) {
        // Its panes have the same numbers.
        for name in PANE {
            program.env_remove(name);
        }
    }
    program.env("PHUX_SOCKET", &socket);
    if let Some(Command::Server(ServerArgs {
        action: Some(ServerAction::Stop { yes, json }),
        ..
    })) = command
    {
        return Some(stop::with(&socket, *yes, json.json, || ends(program)));
    }
    Some(hand_over(program).unwrap_or_else(|failed| does_not_start(&failed)))
}

/// [`run`] for words that this phux can't read, and 1.x may.
pub(crate) fn run_unread(words: &[OsString]) -> Option<ExitCode> {
    let words: Vec<_> = words.iter().map(|word| word.to_string_lossy()).collect();
    let mut words = words
        .iter()
        .map(AsRef::as_ref)
        .take_while(|word| *word != "--");
    let mut socket = None;
    while let Some(word) = words.next() {
        if word == "--socket" {
            socket = words.next().map(PathBuf::from);
        } else if let Some(named) = word.strip_prefix("--socket=") {
            socket = Some(PathBuf::from(named));
        } else if word.starts_with("--remote") || OURS.contains(&word) {
            return None;
        }
    }
    run(None, socket.as_deref())
}

/// What is this program's own, whichever server is named: another version, the
/// files it reads itself, and starting a server.
fn is_ours(command: &Command) -> bool {
    let is_kept_up = |args: &ServerArgs| !matches!(args.action, Some(ServerAction::Stop { .. }));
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
                | Command::Bootstrap(_)
                | Command::Pair(_)
                | Command::Relay(_)
        )
}

/// The commands of [`is_ours`] by name.
const OURS: [&str; 15] = [
    "server",
    "update",
    "upgrade",
    "channel",
    "service",
    "creator",
    "preview-upgrade",
    "theme",
    "omarchy",
    "stdio-bridge",
    "host-pipe",
    "agent-pipe",
    "bootstrap",
    "pair",
    "relay",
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
    let of = std::env::var_os("PHUX_SOCKET").map(PathBuf::from);
    let of = of.and_then(|of| file(&of).ok());
    of.is_some() && of == file(socket).ok()
}

/// Why nothing is handed over.
enum No {
    /// The version it was, when that is known.
    Program(Option<String>),
    /// This phux was started as the program of a 1.x server, and is none.
    OldAtAll,
    /// It ended just now.
    ServerAnyMore,
}

fn refusal(socket: &Path, pid: i32, why: No) -> Refusal {
    let at = format!("at {} (pid {pid})", socket.display());
    let message = match why {
        No::Program(None) => {
            format!("a phux 1.x server runs {at}, and its program is gone from this computer")
        }
        No::Program(Some(version)) => format!(
            "a phux 1.x server ({version}) runs {at}, and that version is gone from this computer"
        ),
        No::OldAtAll => {
            format!("a phux 1.x server runs {at}, and its program turned out to be none of 1.x")
        }
        No::ServerAnyMore => format!("the phux 1.x server {at} has just ended"),
    };
    let remedy = "this phux speaks only 2.0; `phux channel stable` brings one back that speaks \
                  1.x, and ends nothing";
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_FAILURE)
}

/// The program of the server `pid`, which listens on `socket`.
fn kept_by(socket: &Path, pid: i32) -> Result<Kept, No> {
    let is = format!("is-{}", std::process::id());
    let of = format!("of-{}", parent_id());
    if std::env::var(HANDED_BY).is_ok_and(|by| by == is || by == of) {
        return Err(No::OldAtAll);
    }
    let kept = Kept::of(pid)?;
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

    fn path(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.file.as_raw_fd()))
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

    fn path(&self) -> PathBuf {
        self.path.clone()
    }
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

/// Become `program` with the words of this one. Words that came on standard
/// input go on that way, as everybody can read the arguments of a process.
fn hand_over(mut program: Process) -> io::Result<ExitCode> {
    let words = &crate::argv::argv()[1..];
    if !crate::argv::is_on_stdin() {
        let by = format!("is-{}", std::process::id());
        return Err(program.args(words).env(HANDED_BY, by).exec());
    }
    let words: Vec<_> = words
        .iter()
        .map(OsString::as_os_str)
        .map(|word| word.to_string_lossy())
        .collect();
    let mut child = program
        .arg(phux_mcp::words::ON_STDIN)
        .env(HANDED_BY, by_this())
        .stdin(Stdio::piped())
        .spawn()?;
    tell(&mut child, &serde_json::to_vec(&words)?);
    let code = child
        .wait()?
        .code()
        .and_then(|code| u8::try_from(code).ok());
    Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
}

fn by_this() -> String {
    format!("of-{}", std::process::id())
}

/// The words, and what follows them on standard input. One that ends without
/// reading all of it is no fault.
fn tell(child: &mut Child, words: &[u8]) {
    let Some(mut to) = child.stdin.take() else {
        return;
    };
    let words = [words, b"\n"].concat();
    std::thread::spawn(move || {
        to.write_all(&words)?;
        io::copy(&mut io::stdin().lock(), &mut to)
    });
}

/// `phux server stop`, which released versions of 1.x have by another name.
fn ends(mut program: Process) -> ExitCode {
    let ended = program
        .args(["kill", "--server"])
        .env(HANDED_BY, by_this())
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
mod tests {
    use super::*;

    #[test]
    fn nothing_is_handed_to_this_phux_or_to_what_is_none() {
        let own = i32::try_from(std::process::id()).unwrap();
        assert!(Kept::of(own).is_err());
        let mut other = Process::new("sleep").arg("60").spawn().unwrap();
        let pid = i32::try_from(other.id()).unwrap();
        let of_other = Kept::of(pid);
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(of_other.is_err());
    }

    #[test]
    fn a_file_of_another_kind_is_not_trusted() {
        assert!(!is_trusted(&std::fs::metadata("/").unwrap()));
        let this = std::env::current_exe().unwrap();
        assert!(!is_trusted(&std::fs::metadata(this).unwrap()));
    }
}

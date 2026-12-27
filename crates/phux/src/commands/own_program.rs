//! A 1.x server that still runs. This phux speaks only 2.0, so whoever names
//! that server is answered by the program the server runs itself, for as long
//! as it runs. Nothing is kept for it: the system still has that program after
//! an update replaced its file.

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, ExitCode, Stdio};

use phux_config::instance::without_deleted_suffix;
use phux_config::socket::{default_socket_path, is_line_two};
use phux_resource::proc_query::process_executable;

use super::attach::far::is_way;
use super::diagnostics::server_pid;
use super::json_err::{Refusal, codes};
use super::{Command, ServerAction, ServerArgs, socketless_verb, verb_remote};
use crate::exit_codes::EXIT_FAILURE;

/// Answer `command` with the program of the 1.x server on `socket`. `None`
/// when none listens there, or when no server is asked.
pub(crate) fn run(command: Option<&Command>, socket: Option<&Path>) -> Option<ExitCode> {
    if command.is_some_and(is_ours) {
        return None;
    }
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    if is_line_two(&socket) || is_way(&socket) {
        return None;
    }
    let pid = server_pid(&socket)?;
    let Some(program) = program_of(pid) else {
        let message = format!(
            "a phux 1.x server runs at {} (pid {pid}), and its program is gone from this computer",
            socket.display()
        );
        let remedy = "this phux speaks only 2.0; `phux channel stable` brings one back that speaks \
                      1.x, and ends nothing";
        let refusal = Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_FAILURE);
        return Some(refusal.emit(crate::json_output_requested()));
    };
    let mut process = Process::new(program);
    process.arg0("phux").env("PHUX_SOCKET", &socket);
    let failed = match hand_over(process) {
        Ok(code) => return Some(code),
        Err(failed) => failed,
    };
    error!("the program of the phux 1.x server (pid {pid}) does not start: {failed}");
    Some(ExitCode::FAILURE)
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

/// The program that `pid` runs, if it is a phux and not this one.
fn program_of(pid: i32) -> Option<PathBuf> {
    let named = process_executable(pid)?;
    // Whoever names the socket of something else must not start that.
    if without_deleted_suffix(&named).file_name()? != "phux" {
        return None;
    }
    // Linux leads to it also when the file is gone or another.
    let program = if cfg!(target_os = "linux") {
        PathBuf::from(format!("/proc/{pid}/exe"))
    } else {
        named
    };
    let file = |path: &Path| {
        let found = std::fs::metadata(path).ok()?;
        Some((found.dev(), found.ino()))
    };
    let this = std::env::current_exe().ok()?;
    let own = file(&program)?;
    (file(&this) != Some(own)).then_some(program)
}

/// Become `program` with the words of this one. Words that came on standard
/// input go on that way, as everybody can read the arguments of a process.
fn hand_over(mut program: Process) -> io::Result<ExitCode> {
    let words = &crate::argv::argv()[1..];
    if !crate::argv::is_on_stdin() {
        return Err(program.args(words).exec());
    }
    let words: Vec<_> = words
        .iter()
        .map(OsString::as_os_str)
        .map(|word| word.to_string_lossy())
        .collect();
    let mut child = program
        .arg(phux_mcp::words::ON_STDIN)
        .stdin(Stdio::piped())
        .spawn()?;
    tell(&mut child, &serde_json::to_vec(&words)?);
    let code = child
        .wait()?
        .code()
        .and_then(|code| u8::try_from(code).ok());
    Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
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

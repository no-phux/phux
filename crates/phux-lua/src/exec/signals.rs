//! Exit statuses and signals, by the names Rex gives them.

use std::process::ExitStatus;

#[cfg(unix)]
pub(super) fn exit_parts(status: ExitStatus) -> (i32, Option<String>) {
    use std::os::unix::process::ExitStatusExt;
    status.code().map_or_else(
        || (-1, status.signal().map(signal_name)),
        |code| (code, None),
    )
}

#[cfg(not(unix))]
pub(super) fn exit_parts(status: ExitStatus) -> (i32, Option<String>) {
    (status.code().unwrap_or(-1), None)
}

const SIGNALS: &[(&str, i32)] = &[
    ("SIGHUP", 1),
    ("SIGINT", 2),
    ("SIGQUIT", 3),
    ("SIGKILL", 9),
    ("SIGUSR1", 10),
    ("SIGUSR2", 12),
    ("SIGTERM", 15),
];

pub(super) fn signal_name(number: i32) -> String {
    SIGNALS
        .iter()
        .find(|(_, n)| *n == number)
        .map_or_else(|| format!("SIG{number}"), |(name, _)| (*name).to_owned())
}

#[cfg(unix)]
pub(super) fn signal_pid(pid: u32, name: &str) -> bool {
    use rustix::process::{Pid, Signal, kill_process};
    let name = name.to_ascii_uppercase();
    let name = name.strip_prefix("SIG").unwrap_or(&name);
    let signal = match name {
        "HUP" | "1" => Signal::HUP,
        "INT" | "2" => Signal::INT,
        "QUIT" | "3" => Signal::QUIT,
        "KILL" | "9" => Signal::KILL,
        "USR1" => Signal::USR1,
        "USR2" => Signal::USR2,
        "TERM" | "15" => Signal::TERM,
        "STOP" => Signal::STOP,
        "CONT" => Signal::CONT,
        _ => return false,
    };
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return false;
    };
    kill_process(pid, signal).is_ok()
}

#[cfg(not(unix))]
pub(super) fn signal_pid(_pid: u32, _name: &str) -> bool {
    false
}

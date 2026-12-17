//! `phux resume-then-shell`: run a resumed OSC 7577 command, then the pane's
//! shell in its place.
//!
//! The command runs with no shell, so its arguments stay text. This process
//! stands where the pane's shell stood: the command is its child, in its own
//! process group in the foreground, as a shell starts a job. When the command
//! exits, this process becomes the shell, in the same directory.

use std::ffi::OsString;
use std::os::unix::process::CommandExt as _;
use std::process::{Command, ExitCode};

use rustix::process::{Pid, Signal, WaitOptions};

/// `COUNT SHELL... PROGRAM...`: the shell's argv and the program's.
fn split(args: &[OsString]) -> Option<(&[OsString], &[OsString])> {
    let (count, rest) = args.split_first()?;
    let count: usize = count.to_str()?.parse().ok()?;
    (1..=rest.len())
        .contains(&count)
        .then(|| rest.split_at(count))
}

/// Run the program to its end, then replace this process with the shell.
pub(crate) fn run(args: &[OsString]) -> ExitCode {
    let Some((shell, program)) = split(args) else {
        error!("usage: phux resume-then-shell COUNT SHELL... PROGRAM...");
        return ExitCode::from(2);
    };
    if let Some((name, rest)) = program.split_first() {
        match Command::new(name).args(rest).process_group(0).spawn() {
            Ok(child) => wait_in_foreground(child.id()),
            Err(err) => error!("could not start {}: {err}", name.to_string_lossy()),
        }
    }
    let err = Command::new(&shell[0]).args(&shell[1..]).exec();
    error!("could not exec {}: {err}", shell[0].to_string_lossy());
    ExitCode::from(126)
}

/// Give the terminal to the child's group and wait for it to exit. A stop
/// (it touched the terminal before the handover, or a suspend) is resumed:
/// there is no job control to return to. Then take the terminal back.
fn wait_in_foreground(child: u32) {
    let tty = std::io::stdin();
    let Some(pid) = i32::try_from(child).ok().and_then(Pid::from_raw) else {
        return;
    };
    let _ = rustix::termios::tcsetpgrp(&tty, pid);
    loop {
        match rustix::process::waitpid(Some(pid), WaitOptions::UNTRACED) {
            Ok(Some((_, status))) if status.stopped() => {
                let _ = rustix::termios::tcsetpgrp(&tty, pid);
                let _ = rustix::process::kill_process_group(pid, Signal::CONT);
            }
            Err(rustix::io::Errno::INTR) => {}
            _ => break,
        }
    }
    // This group is in the background now, where SIGTTOU would stop it; with
    // the signal blocked the change goes through. Exec preserves the mask,
    // so put it back before handing control to the interactive shell.
    let mut ttou = nix::sys::signal::SigSet::empty();
    ttou.add(nix::sys::signal::Signal::SIGTTOU);
    if let Ok(previous) = ttou.thread_swap_mask(nix::sys::signal::SigmaskHow::SIG_BLOCK) {
        let _ = rustix::termios::tcsetpgrp(&tty, rustix::process::getpgrp());
        let _ = previous.thread_set_mask();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_count_splits_the_shell_from_the_program() {
        let args = words(&["2", "/bin/zsh", "-l", "claude", "--", "-l"]);
        let (shell, program) = split(&args).unwrap();
        assert_eq!(shell, words(&["/bin/zsh", "-l"]));
        assert_eq!(program, words(&["claude", "--", "-l"]));
        for bad in [&[][..], &["0", "sh"], &["3", "sh"], &["x", "sh"]] {
            assert!(split(&words(bad)).is_none(), "{bad:?}");
        }
    }
}

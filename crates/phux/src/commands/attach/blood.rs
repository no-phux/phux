//! Attaching with the Blood terminal client (`blood/client`) in place of the
//! TUI built into this binary. Only a build with the `blood-tui` feature has
//! it, and only a process that sets [`CLIENT_ENV`] uses it.
//!
//! phux does everything up to the attach (the socket, the server, the session)
//! and hands the client a cooked terminal. The client is a child and not an
//! exec, so a client that crashes does not take the way back to a usable
//! terminal with it. A client that cannot be used ends the attach with the
//! reason: falling back to the built-in TUI would hide which one ran.

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use phux_client::attach::{AttachEnd, AttachError, Dial};
use phux_protocol::wire::frame::{AttachTarget, RolePolicy};
use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
use tokio::signal::unix::{SignalKind, signal};

/// The Blood client's executable. Unset or empty means the built-in TUI.
pub(crate) const CLIENT_ENV: &str = "PHUX_BLOOD_TUI";

/// What a client that died without cleaning up may have left on: the
/// synchronized update, paste, focus, colour-scheme and mouse reports, the
/// Kitty keyboard, styles, the cursor's colour and hiding, and the alternate
/// screen. The cursor is saved just before the last, which would otherwise
/// move it on a client that never left the primary screen.
const RESET: &[u8] = b"\x1b[?2026l\x1b[?2004l\x1b[?1004l\x1b[?2031l\x1b[?1003l\x1b[?1002l\
\x1b[?1000l\x1b[?1006l\x1b[<u\x1b[0m\x1b]112\x07\x1b[?25h\x1b7\x1b[?1049l";

/// The client this process was asked to attach with.
pub(super) fn requested() -> Option<PathBuf> {
    std::env::var_os(CLIENT_ENV)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Run `client` until it ends. A named session the server does not hold is
/// refused first, so the caller says so as it does for the built-in TUI. A
/// client that fails is reported on the restored terminal and exits the process.
pub(super) async fn attach(
    client: &Path,
    dial: &Dial,
    target: &AttachTarget,
    recording: bool,
) -> Result<AttachEnd, AttachError> {
    if let (Dial::Uds(socket), AttachTarget::ByName(name)) = (dial, target)
        && let Ok(view) = phux_client::state::get_state(socket).await
        && super::local::session_is_missing(view.snapshot(), name)
    {
        return Err(AttachError::Refused(format!("no session named {name}")));
    }
    let args = match arguments(dial, target, recording) {
        Ok(args) => args,
        Err(reason) => fail(&reason),
    };
    match run(client, &args).await {
        Ok(status) if status.success() => Ok(AttachEnd::Detached { reason: None }),
        Ok(status) => fail(&format!("{} {}", client.display(), ending(status))),
        Err(err) => fail(&format!("could not run {}: {err}", client.display())),
    }
}

/// The client's command line, or what this attach asks for that the client
/// has no way to be told.
fn arguments(dial: &Dial, target: &AttachTarget, recording: bool) -> Result<Vec<OsString>, String> {
    let Dial::Uds(socket) = dial else {
        return Err("it only attaches to a server on this machine".to_owned());
    };
    if recording {
        return Err("it does not record (--rec)".to_owned());
    }
    let mut args: Vec<OsString> = vec!["attach".into(), socket.into()];
    match target {
        AttachTarget::Last => {}
        AttachTarget::ByName(name) => args.extend(["--name".into(), name.into()]),
        AttachTarget::ById(id) => args.extend(["--id".into(), id.get().to_string().into()]),
        // CreateIfMissing, or a target newer than this client's arguments.
        _ => return Err("it only attaches to a session that exists".to_owned()),
    }
    let role = phux_tui::attach::attach_role();
    if role == RolePolicy::VIEWER {
        args.push("--viewer".into());
    } else if role == RolePolicy::TAKEOVER {
        args.push("--take".into());
    }
    if phux_tui::attach::size_locked() {
        args.push("--lock-size".into());
    }
    Ok(args)
}

/// Run the client on this terminal and put the terminal back if it failed.
async fn run(client: &Path, args: &[OsString]) -> io::Result<ExitStatus> {
    let stdin = io::stdin();
    let before = tcgetattr(&stdin)?;
    // Caught before the client starts, so none of them ends phux while the
    // client still has the terminal in raw mode.
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    // Which build started it decides where its state is, and it cannot tell.
    // What it has phux do is done by this same binary, and not one on PATH.
    let mut child = tokio::process::Command::new(client)
        .args(args)
        .env("PHUX_PROFILE", phux_config::instance::profile())
        .env("PHUX_BIN", std::env::current_exe()?)
        .spawn()?;
    let status = loop {
        let caught = tokio::select! {
            status = child.wait() => break status?,
            _ = terminate.recv() => nix::sys::signal::Signal::SIGTERM,
            _ = hangup.recv() => nix::sys::signal::Signal::SIGHUP,
            _ = interrupt.recv() => nix::sys::signal::Signal::SIGINT,
        };
        if let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
            let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), caught);
        }
    };
    if !status.success() {
        let _ = tcsetattr(&stdin, OptionalActions::Flush, &before);
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(RESET);
        let _ = stdout.flush();
    }
    Ok(status)
}

/// How a failed client ended.
fn ending(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exited with status {code}"),
        (None, Some(signal)) => format!("was stopped by signal {signal}"),
        (None, None) => "ended".to_owned(),
    }
}

fn fail(reason: &str) -> ! {
    error!("the Blood client ({CLIENT_ENV}) cannot attach: {reason}");
    hint!("the session is still on the server; unset {CLIENT_ENV} to attach with the built-in UI");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::Path;

    use phux_client::attach::Dial;
    use phux_protocol::wire::frame::AttachTarget;

    use super::arguments;

    #[test]
    fn a_session_is_named_only_when_the_attach_names_one() {
        let local = Dial::uds(Path::new("/run/s"));
        for (target, told) in [
            (AttachTarget::Last, vec!["attach", "/run/s"]),
            (
                AttachTarget::ByName("--id".to_owned()),
                vec!["attach", "/run/s", "--name", "--id"],
            ),
        ] {
            let told = told.into_iter().map(OsString::from).collect();
            assert_eq!(arguments(&local, &target, false), Ok(told));
        }
    }

    #[test]
    fn what_the_client_cannot_be_told_is_refused() {
        let local = Dial::uds(Path::new("/run/s"));
        assert!(arguments(&local, &AttachTarget::Last, true).is_err());
    }
}

//! The terminal UI: `bphux` (`blood/client`), which a release carries in its own
//! executable ([`client`]). [`CLIENT_ENV`] names another one.
//!
//! phux does everything up to the attach (the socket, the server, the session)
//! and hands the client a cooked terminal. The client is a child and not an
//! exec, so a client that crashes does not take the way back to a usable
//! terminal with it. One that cannot be used ends the attach with the reason.
//!
//! It only connects to Unix sockets. For a server on another machine this
//! process keeps the link and gives the client a socket of its own ([`bridge`]).

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use super::bridge::{Bridge, Ending};
use super::far::{self, WAY_ENV};
use phux_client::attach::connection::Connection;
use phux_client::attach::{AttachError, Dial};
use phux_client_runtime::session::Session;
use phux_config::socket::{default_socket_path, is_line_two};
use phux_protocol::wire::frame::{AttachTarget, RolePolicy};
use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};

use super::{asks, lost::Lost};
use crate::commands::rec::RecordSpec;

mod cast;
mod client;
mod computers;
mod record;
mod words;

use client::Client;
pub(super) use client::is_here;
use computers::{host_arguments, others};

/// The executable of a Blood client to use in place of the one phux chooses.
pub(crate) const CLIENT_ENV: &str = "PHUX_BLOOD_TUI";

/// What a client that died without cleaning up may have left on: the
/// synchronized update, paste, focus, colour-scheme and mouse reports, the
/// Kitty keyboard, styles, the cursor's colour and hiding, the margins, and
/// the alternate screen. The cursor is saved just before the last two, which
/// would otherwise move it on a client that never left the primary screen.
const RESET: &[u8] = b"\x1b[?2026l\x1b[?2004l\x1b[?1004l\x1b[?2031l\x1b[?1003l\x1b[?1002l\
\x1b[?1000l\x1b[?1006l\x1b[<u\x1b[0m\x1b]112\x07\x1b[?25h\x1b7\x1b[?69l\x1b[r\x1b[?1049l";

/// From how many bytes on glibc maps memory by itself. The client holds two
/// 256 KiB pages for each terminal, mostly untouched, and mapped ones take only
/// what is used: 8 MB in place of 22 with 30 panes. glibc raises its own limit
/// with use, unless it is told one.
const MMAP_FROM: &str = "MALLOC_MMAP_THRESHOLD_";

/// A client that failed sooner than this never showed the session.
const EARLY: Duration = Duration::from_secs(2);
/// A client that crashes again sooner than this after it was started anew would
/// go on doing so.
const STEADY: Duration = Duration::from_secs(30);

/// Show the session until the person leaves. A named session the server does not
/// hold is refused first. A client that crashes is started again in the session
/// it showed, as everything else is on the server; but not one that crashed
/// within [`STEADY`] of that, nor in the middle of a recording. One that fails is
/// reported on the restored terminal and exits the process.
///
/// # Errors
///
/// Why there was no attach, or none any more. What is
/// [`AttachError::Disconnected`] has been said.
pub(crate) async fn attach(
    dial: &Dial,
    target: &AttachTarget,
    rec: Option<&RecordSpec>,
    mut card: Option<String>,
) -> Result<(), AttachError> {
    // It says why not.
    super::interactive_tty_preflight().map_err(|_| AttachError::Disconnected)?;
    let client = match client::chosen().await {
        Ok(client) => client,
        Err(why) => {
            error!("the terminal UI cannot start: {why}");
            return Err(AttachError::Disconnected);
        }
    };
    let (mut tap, recording) = match rec.map(|spec| record::start(&spec.cast_path)) {
        Some(started) => started.map(|(tap, recording)| (Some(tap), Some(recording)))?,
        None => (None, None),
    };
    let mut target = target.clone();
    let mut restarted: Option<Instant> = None;
    let end = loop {
        let end = attached(
            client.path(),
            dial,
            &target,
            tap.take(),
            card.take(),
            restarted.is_some(),
        )
        .await;
        match end {
            Err(NotOver::Crashed { reason, session })
                if rec.is_none() && restarted.is_none_or(|at| at.elapsed() > STEADY) =>
            {
                warn!("the terminal UI failed and starts again: {reason}");
                if let Some(session) = session {
                    target = AttachTarget::ByName(session);
                }
                restarted = Some(Instant::now());
            }
            end => break end,
        }
    };
    // The person has the terminal back, and hears of it once.
    if let Some(why) = recording.and_then(record::Recording::finish) {
        warn!("the recording is not complete: {why}");
    }
    match end {
        Ok(()) => Ok(()),
        Err(NotOver::Refused(error)) => Err(error),
        // This process becomes another, which knows nothing of the recording.
        Err(NotOver::Elsewhere(to)) => {
            super::finalize_recording(rec);
            go_to(&to)
        }
        Err(NotOver::Client { reason, early }) => {
            if early {
                client.forget();
            }
            super::finalize_recording(rec);
            fail(&client, &reason)
        }
        Err(NotOver::Crashed { reason, .. }) => {
            super::finalize_recording(rec);
            fail(&client, &reason)
        }
        Err(NotOver::Asked(code)) => {
            super::finalize_recording(rec);
            std::process::exit(code)
        }
    }
}

/// Why an attach did not end with a detach.
enum NotOver {
    /// What the caller reports.
    Refused(AttachError),
    /// The client cannot do it, or failed: `early` before it showed anything.
    Client { reason: String, early: bool },
    /// It crashed while it showed `session`.
    Crashed {
        reason: String,
        session: Option<String>,
    },
    /// One of the [`Signals`] ended it, and this is how a shell calls that.
    Asked(i32),
    /// It goes on as an attach to another machine.
    Elsewhere(String),
}

impl NotOver {
    const fn cannot(reason: String) -> Self {
        Self::Client {
            reason,
            early: true,
        }
    }
}

impl From<AttachError> for NotOver {
    fn from(error: AttachError) -> Self {
        Self::Refused(error)
    }
}

/// Refuses a server or a named session that is not there, in better words than
/// the client has.
async fn is_there(socket: &Path, target: &AttachTarget) -> Result<(), AttachError> {
    let _reached = UnixStream::connect(socket).await.map_err(AttachError::Io)?;
    if let AttachTarget::ByName(name) = target
        && let Ok(view) = phux_client::state::get_state(socket).await
        && super::local::session_is_missing(view.snapshot(), name)
    {
        return Err(AttachError::Refused(format!("no session named {name}")));
    }
    Ok(())
}

/// Whether to greet with 2.0 there. A 1.x server refuses that greeting, and over
/// QUIC the connection ends before its words arrive, so there it is asked.
async fn speaks_two(dial: &Dial) -> bool {
    let loses_words = matches!(dial, Dial::Quic(_) | Dial::Iroh(_));
    is_line_two(&default_socket_path())
        && !(loses_words && Connection::connect_dial(dial).await.is_ok())
}

async fn attached(
    client: &Path,
    dial: &Dial,
    target: &AttachTarget,
    tap: Option<record::Tap>,
    card: Option<String>,
    again: bool,
) -> Result<(), NotOver> {
    if let Dial::Uds(socket) = dial
        && !far::is_way(socket)
    {
        is_there(socket, target).await?;
    }
    // Refused before anything is dialed.
    let asked = arguments(target, again).map_err(NotOver::cannot)?;
    // First, so that a failure is said on an untouched terminal.
    let first = match dial {
        Dial::Uds(_) => None,
        _ => {
            let (first, is_two) = tokio::join!(Session::dial(dial), speaks_two(dial));
            Some((first.map_err(AttachError::from)?, is_two))
        }
    };
    // Caught before there is a socket to clean up or a client that has the
    // terminal in raw mode: phux outlives both.
    let signals = Signals::watch().map_err(AttachError::Io)?;
    let bridge = match first {
        Some((first, is_two)) => Some(Bridge::open(dial, first, is_two).map_err(AttachError::Io)?),
        None => None,
    };
    let (socket, host) = match (&bridge, dial) {
        (None, Dial::Uds(socket)) => (
            socket.as_path(),
            far::behind(socket).map_or_else(Vec::new, host_arguments),
        ),
        (Some(bridge), _) => {
            let there = (dial.peer_label(), bridge.through());
            (bridge.socket(), host_arguments(there))
        }
        (None, _) => {
            let reason = "it only attaches over a Unix socket";
            return Err(NotOver::cannot(reason.to_owned()));
        }
    };
    let mut args: Vec<OsString> = vec!["attach".into(), socket.into()];
    args.extend(asked);
    if tap.is_some() {
        args.push("--recorded".into());
    }
    if let Some(card) = card {
        args.extend(["--card".into(), card.into()]);
    }
    args.extend(others(&host));
    args.extend(host);
    let handoff = phux_config::instance::state_dir()
        .join(format!("switch-{}", uuid::Uuid::new_v4().simple()));
    args.extend(["--handoff".into(), handoff.clone().into()]);
    let started = Instant::now();
    // The socket is gone from here on, whatever is said next.
    let (ran, crash, ending) = run(client, &args, bridge, signals, tap).await;
    let elsewhere = std::fs::read_to_string(&handoff).ok();
    let _ = std::fs::remove_file(&handoff);
    let place = handoff.with_extension("at");
    let session = std::fs::read_to_string(&place).ok();
    let _ = std::fs::remove_file(&place);
    match ending {
        Some(Ending::NeverAttached(error)) => return Err(error.into()),
        Some(Ending::Over(outcome)) => return Err(lost(dial, &outcome)),
        None => {}
    }
    if let Some(elsewhere) = elsewhere {
        return Err(NotOver::Elsewhere(elsewhere));
    }
    match ran {
        Ok(status) if status.code() == Some(words::SERVER_GONE) => {
            let gone = matches!(dial, Dial::Uds(socket) if !socket.exists());
            Err(lost(
                dial,
                &if gone {
                    Lost::SocketGone
                } else {
                    Lost::TimedOut
                },
            ))
        }
        // It is said, and no other way there finds more.
        Ok(status) if status.code() == Some(words::NOTHING_OPEN) => {
            Err(AttachError::Disconnected.into())
        }
        Ok(status) if status.success() => Ok(()),
        Ok(status) => {
            if let Some(code @ (129 | 130 | 143)) = status.code() {
                return Err(NotOver::Asked(code));
            }
            // Two signals that nobody can catch, or that ask.
            let killed = matches!(status.signal(), Some(9 | 15));
            let early = started.elapsed() < EARLY && !killed;
            Err(match crash {
                Some(reason) if !early && !killed => NotOver::Crashed { reason, session },
                crash => NotOver::Client {
                    reason: crash
                        .unwrap_or_else(|| format!("{} {}", client.display(), ending_of(status))),
                    early,
                },
            })
        }
        Err(err) => Err(NotOver::cannot(format!(
            "could not run {}: {err}",
            client.display()
        ))),
    }
}

/// Says why the server is of no more use.
fn lost(dial: &Dial, why: &Lost) -> NotOver {
    crate::output::error_block(why.lines(dial).iter().map(String::as_str));
    AttachError::Disconnected.into()
}

/// Become `phux attach` for the machine and its session that the client was
/// asked to go to.
fn go_to(elsewhere: &str) -> ! {
    use std::os::unix::process::CommandExt as _;
    let (host, session) = elsewhere.split_once('\n').unwrap_or((elsewhere, ""));
    let phux = std::env::current_exe().unwrap_or_else(|_| "phux".into());
    let error = std::process::Command::new(phux)
        .args(computers::attach_to(host, session))
        .exec();
    error!("could not go to {session} on {host}: {error}");
    std::process::exit(1)
}

/// What this attach asks for, or the part the client has no way to be told.
/// `again`: another client was there before it.
fn arguments(target: &AttachTarget, again: bool) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = Vec::new();
    match target {
        AttachTarget::Last => {}
        AttachTarget::ByName(name) => args.extend(["--name".into(), name.into()]),
        AttachTarget::ById(id) => args.extend(["--id".into(), id.get().to_string().into()]),
        // CreateIfMissing, or a target newer than this client's arguments.
        _ => return Err("it only attaches to a session that exists".to_owned()),
    }
    let role = asks::role();
    if role == RolePolicy::VIEWER {
        args.push("--viewer".into());
    } else if role == RolePolicy::TAKEOVER && !again {
        // Taking the wheel is one deliberate act.
        args.push("--take".into());
    }
    if asks::locks_size() {
        args.push("--lock-size".into());
    }
    if again {
        args.push("--again".into());
    }
    Ok(args)
}

/// Run the client on this terminal and put the terminal back if it failed.
/// The second is what is to be said of a crash. The third is why the server on
/// another machine is of no more use, which ends the client.
async fn run(
    client: &Path,
    args: &[OsString],
    mut bridge: Option<Bridge>,
    signals: Signals,
    tap: Option<record::Tap>,
) -> (io::Result<ExitStatus>, Option<String>, Option<Ending>) {
    let (mut crash, mut ending) = (None, None);
    let status = match drive(client, args, &mut bridge, signals, tap, &mut ending).await {
        Ok((status, words)) => {
            crash = words.over(status).await;
            Ok(status)
        }
        Err(error) => Err(error),
    };
    if let Some(bridge) = bridge {
        bridge.finish().await;
    }
    (status, crash, ending)
}

async fn drive(
    client: &Path,
    args: &[OsString],
    bridge: &mut Option<Bridge>,
    mut signals: Signals,
    tap: Option<record::Tap>,
    ending: &mut Option<Ending>,
) -> io::Result<(ExitStatus, words::Words)> {
    let stdin = io::stdin();
    let before = tcgetattr(&stdin)?;
    // Which build started it decides where its state is, and it cannot tell.
    // What it has phux do is done by this same binary, and not one on PATH.
    let mut command = tokio::process::Command::new(client);
    if bridge.is_some() {
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("PHUX_WORKLOAD_") {
                command.env_remove(name);
            }
        }
    }
    // Without a recording the client has the terminal itself.
    if tap.is_some() {
        command.stdout(std::process::Stdio::piped());
    }
    if std::env::var_os(MMAP_FROM).is_none() {
        command.env(MMAP_FROM, "131072");
    }
    if let Some(bridge) = bridge.as_ref() {
        command.env(WAY_ENV, bridge.socket());
    }
    let mut child = command
        .args(args)
        .env("PHUX_PROFILE", phux_config::instance::profile())
        .env("PHUX_BIN", std::env::current_exe()?)
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let words = (child.stderr.take())
        .map(words::Words::hear)
        .ok_or(io::ErrorKind::BrokenPipe)?;
    let relay = (child.stdout.take().zip(tap)).map(|(from, tap)| record::Relay::start(from, tap));
    let status = loop {
        let caught = tokio::select! {
            status = child.wait() => break status?,
            caught = signals.next() => caught,
            over = server_lost(bridge), if ending.is_none() => {
                *ending = Some(over);
                nix::sys::signal::Signal::SIGTERM
            }
        };
        if let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
            let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), caught);
        }
    };
    if let Some(relay) = relay {
        relay.rest().await;
    }
    if !status.success() {
        let _ = tcsetattr(&stdin, OptionalActions::Flush, &before);
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(RESET);
        let _ = stdout.flush();
    }
    Ok((status, words))
}

/// The signals that end an attach. The client gets them passed on.
struct Signals {
    terminate: tokio::signal::unix::Signal,
    hangup: tokio::signal::unix::Signal,
    interrupt: tokio::signal::unix::Signal,
}

impl Signals {
    fn watch() -> io::Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            hangup: signal(SignalKind::hangup())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    async fn next(&mut self) -> nix::sys::signal::Signal {
        tokio::select! {
            _ = self.terminate.recv() => nix::sys::signal::Signal::SIGTERM,
            _ = self.hangup.recv() => nix::sys::signal::Signal::SIGHUP,
            _ = self.interrupt.recv() => nix::sys::signal::Signal::SIGINT,
        }
    }
}

async fn server_lost(bridge: &mut Option<Bridge>) -> Ending {
    match bridge {
        Some(bridge) => bridge.ended().await,
        None => std::future::pending().await,
    }
}

/// How a failed client ended.
fn ending_of(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exited with status {code}"),
        (None, Some(signal)) => format!("was stopped by signal {signal}"),
        (None, None) => "ended".to_owned(),
    }
}

fn fail(client: &Client, reason: &str) -> ! {
    error!("the terminal UI failed: {reason}");
    match client {
        Client::Named(_) => hint!(
            "the session is still on the server; unset {CLIENT_ENV} to attach with phux's own client"
        ),
        Client::Own(_) => hint!("the session is still on the server; attach again"),
    }
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use phux_protocol::wire::frame::AttachTarget;

    use super::arguments;

    #[test]
    fn a_session_is_named_only_when_the_attach_names_one() {
        for (target, told) in [
            (AttachTarget::Last, vec![]),
            (
                AttachTarget::ByName("--id".to_owned()),
                vec!["--name", "--id"],
            ),
        ] {
            let told = told.into_iter().map(OsString::from).collect();
            assert_eq!(arguments(&target, false), Ok(told));
        }
    }

    #[test]
    fn what_the_client_cannot_be_told_is_refused() {
        let target = AttachTarget::CreateIfMissing {
            name: "new".to_owned(),
            command: None,
            cwd: None,
        };
        assert!(arguments(&target, false).is_err());
    }
}

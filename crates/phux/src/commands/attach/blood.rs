//! Attaching with the Blood terminal client (`blood/client`) in place of the
//! TUI built into this binary. Only a build with the `blood-tui` feature has
//! it: the `blood` channel, which carries the client and uses it by itself
//! ([`client`]), and a developer's, which is told one by [`CLIENT_ENV`].
//!
//! phux does everything up to the attach (the socket, the server, the session)
//! and hands the client a cooked terminal. The client is a child and not an
//! exec, so a client that crashes does not take the way back to a usable
//! terminal with it. A client that was named and cannot be used ends the
//! attach with the reason: falling back to the built-in TUI would hide which
//! one ran. The one phux carries gives way to it, and says so.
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
use super::far::WAY_ENV;
use phux_client::attach::{AttachEnd, AttachError, Dial};
use phux_client_runtime::session::Session;
use phux_protocol::wire::frame::{AttachTarget, RolePolicy};
use phux_tui::attach::hosts;
use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
use tokio::signal::unix::{SignalKind, signal};

use super::reconnect::{ReconnectOutcome, reconnect_failure_lines, reconnect_policy};
use crate::commands::rec::RecordSpec;

mod client;
mod record;
mod words;

pub(super) use client::{Client, chosen};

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

/// Run `client` until it ends. A named session the server does not hold is
/// refused first, so the caller says so as it does for the built-in TUI. A
/// client that crashes is started again in the session it showed, as everything
/// else is on the server; but not one that crashed within [`STEADY`] of that,
/// nor in the middle of a recording. A client that fails is reported on the restored terminal and exits the
/// process. None: phux's own client could not attach, which has been said, and
/// the caller goes on with the built-in TUI.
pub(super) async fn attach(
    client: &Client,
    dial: &Dial,
    target: &AttachTarget,
    rec: Option<&RecordSpec>,
) -> Option<Result<AttachEnd, AttachError>> {
    let (mut tap, recording) = match rec.map(|spec| record::start(&spec.cast_path)) {
        Some(Ok((tap, recording))) => (Some(tap), Some(recording)),
        Some(Err(error)) => return Some(Err(error)),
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
            restarted.is_some(),
        )
        .await;
        match end {
            Err(NotOver::Crashed { reason, session })
                if rec.is_none() && restarted.is_none_or(|at| at.elapsed() > STEADY) =>
            {
                warn!("the Blood UI failed and starts again: {reason}");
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
        Err(NotOver::Refused(error)) => Some(Err(error)),
        // This process becomes another, which knows nothing of the recording.
        Err(NotOver::Elsewhere(to)) => {
            super::finalize_recording(rec);
            go_to(&to)
        }
        // The built-in TUI records from the start again.
        Err(NotOver::Client {
            reason,
            early: true,
        }) if matches!(client, Client::Own(_)) => {
            client.forget();
            warn!("the Blood UI cannot attach ({reason}); using the Rust UI");
            None
        }
        Err(NotOver::Client { reason, .. } | NotOver::Crashed { reason, .. }) => {
            super::finalize_recording(rec);
            fail(client, &reason)
        }
        Ok(end) => Some(Ok(end)),
    }
}

/// Why an attach did not end with a detach.
enum NotOver {
    /// What the caller reports as it does for the built-in TUI.
    Refused(AttachError),
    /// The client cannot do it, or failed: `early` before it showed anything.
    Client { reason: String, early: bool },
    /// It crashed while it showed `session`.
    Crashed {
        reason: String,
        session: Option<String>,
    },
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

async fn attached(
    client: &Path,
    dial: &Dial,
    target: &AttachTarget,
    tap: Option<record::Tap>,
    again: bool,
) -> Result<AttachEnd, NotOver> {
    if let (Dial::Uds(socket), AttachTarget::ByName(name)) = (dial, target)
        && !super::far::is_way(socket)
        && let Ok(view) = phux_client::state::get_state(socket).await
        && super::local::session_is_missing(view.snapshot(), name)
    {
        return Err(AttachError::Refused(format!("no session named {name}")).into());
    }
    // Refused before anything is dialed.
    let asked = arguments(target, again).map_err(NotOver::cannot)?;
    // First, so that a failure is said on an untouched terminal.
    let first = match dial {
        Dial::Uds(_) => None,
        _ => Some(Session::dial(dial).await.map_err(AttachError::from)?),
    };
    // Caught before there is a socket to clean up or a client that has the
    // terminal in raw mode: phux outlives both.
    let signals = Signals::watch().map_err(AttachError::Io)?;
    let bridge = match first {
        Some(first) => Some(Bridge::open(dial, first).map_err(AttachError::Io)?),
        None => None,
    };
    let (socket, host) = match (&bridge, dial) {
        (None, Dial::Uds(socket)) => (
            socket.as_path(),
            super::far::behind(socket).map_or_else(Vec::new, host_arguments),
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
        // It waited as long as the built-in TUI does.
        Ok(status) if status.code() == Some(words::SERVER_GONE) => {
            let gone = matches!(dial, Dial::Uds(socket) if !socket.exists());
            Err(lost(
                dial,
                &if gone {
                    ReconnectOutcome::SocketGone
                } else {
                    ReconnectOutcome::TimedOut
                },
            ))
        }
        // It is said, and no other way there finds more.
        Ok(status) if status.code() == Some(words::NOTHING_OPEN) => {
            Err(AttachError::Disconnected.into())
        }
        Ok(status) if status.success() => Ok(AttachEnd::Detached { reason: None }),
        Ok(status) => {
            let asked_to_end = ended_by_request(status);
            let early = started.elapsed() < EARLY && !asked_to_end;
            Err(match crash {
                Some(reason) if !early && !asked_to_end => NotOver::Crashed { reason, session },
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

/// Says why the server is of no more use, as for the built-in TUI.
fn lost(dial: &Dial, outcome: &ReconnectOutcome) -> NotOver {
    let lines = reconnect_failure_lines(outcome, reconnect_policy(dial).deadline);
    crate::output::error_block(lines.iter().map(String::as_str));
    AttachError::Disconnected.into()
}

/// Become `phux attach` for the machine and its session that the client was
/// asked to go to, as the built-in TUI does.
fn go_to(elsewhere: &str) -> ! {
    use std::os::unix::process::CommandExt as _;
    let (host, session) = elsewhere.split_once('\n').unwrap_or((elsewhere, ""));
    let phux = std::env::current_exe().unwrap_or_else(|_| "phux".into());
    let error = std::process::Command::new(phux)
        .args(hosts::switch_args(host, session))
        .exec();
    error!("could not go to {session} on {host}: {error}");
    std::process::exit(1)
}

/// The computers that the person can go to from this one, by a way through the
/// server here, and back.
fn others(host: &[OsString]) -> Vec<OsString> {
    let mut names = super::far::all_linked();
    if let Some(at) = host.get(1).filter(|_| !names.is_empty()) {
        names.retain(|name| at != name.as_str());
        names.push(hosts::LOCAL_HOST.to_owned());
    }
    let each = names.into_iter();
    each.flat_map(|name| ["--linked".into(), name.into()])
        .collect()
}

/// What the client is told of a server on another machine: its name, how it
/// is reached, and whether this machine's ssh-agent is served to it.
fn host_arguments((label, through): (String, &str)) -> Vec<OsString> {
    let name = match hosts::recorded_origin() {
        Some(hosts::AttachOrigin::Remote(name)) => Some(name),
        _ => None,
    };
    let forwards_agent = name.as_ref().is_some_and(|name| {
        phux_config::loader::load().is_ok_and(|config| {
            (config.remote.iter()).any(|entry| entry.name == *name && entry.forward_agent)
        })
    });
    let mut args: Vec<OsString> = vec![
        "--host".into(),
        name.unwrap_or(label).into(),
        "--transport".into(),
        through.into(),
    ];
    if forwards_agent {
        args.push("--agent".into());
    }
    args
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
    let role = phux_tui::attach::attach_role();
    if role == RolePolicy::VIEWER {
        args.push("--viewer".into());
    } else if role == RolePolicy::TAKEOVER && !again {
        // Taking the wheel is one deliberate act.
        args.push("--take".into());
    }
    if phux_tui::attach::size_locked() {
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

/// Whether the client left because it was told to: what a shell calls the end by
/// one of the [`Signals`], and the two signals nobody can catch or that ask.
fn ended_by_request(status: ExitStatus) -> bool {
    matches!(status.code(), Some(129 | 130 | 143)) || matches!(status.signal(), Some(9 | 15))
}

fn fail(client: &Client, reason: &str) -> ! {
    match client {
        Client::Named(_) => {
            error!("the Blood client ({CLIENT_ENV}) cannot attach: {reason}");
            hint!(
                "the session is still on the server; unset {CLIENT_ENV} to attach with the built-in UI"
            );
        }
        Client::Own(_) => {
            error!("the Blood UI failed: {reason}");
            hint!(
                "the session is still on the server; attach again, or with {}=rust for the Rust UI",
                client::UI_ENV
            );
        }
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

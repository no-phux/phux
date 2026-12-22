//! Whether this process runs in the pane its environment names.
//!
//! phux gives every pane `PHUX_TERMINAL_ID`, and every process the pane
//! starts inherits it, including one that later leaves: a daemon, a service
//! an agent started, a program in another multiplexer. So the variable is
//! only a claim. [`resolve`] confirms it against the processes: the pane's
//! own process, as its server reports it, must be an ancestor of this one or
//! lead its session.
//!
//! This keeps phux from acting for the wrong pane by mistake. It is not a
//! security boundary: every process that reaches the owner's socket already
//! has the owner's rights, and can name any pane outright.

use std::path::Path;
use std::time::Duration;

use phux_core::process::TerminalProcessState;
use phux_protocol::ids::ResourceId;
use phux_resource::proc_query::lineage;

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::spawn::{TERMINAL_ID_ENV, parse_terminal_id, same_socket};

/// How long a pane's server has to answer. A live pane has a live server, so
/// this is only spent on one that is wedged or restarting in place.
const DEADLINE: Duration = Duration::from_secs(5);
/// Pause before asking again a server that hung up mid-exchange, as one does
/// when it re-executes itself for an upgrade.
const RETRY_PAUSE: Duration = Duration::from_millis(200);

/// The pane this process runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnPane {
    /// The environment names no pane on this server.
    None,
    /// This process runs in this pane.
    Confirmed(u32),
    /// The environment names a pane, but nothing shows this process is in it.
    Unconfirmed(Unconfirmed),
}

/// A pane this process was told it runs in, and why phux does not agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unconfirmed {
    /// The pane as `PHUX_TERMINAL_ID` names it, `@5`.
    pub claimed: String,
    /// Why it could not be confirmed, as a clause.
    pub reason: String,
    /// The pane's id when this is a server hook and the pane is the one its
    /// event is about: what the hook acts on, never who it is.
    pub hook_subject: Option<u32>,
}

impl std::fmt::Display for Unconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{TERMINAL_ID_ENV} names pane {}, but {}",
            self.claimed, self.reason
        )
    }
}

impl OwnPane {
    /// The pane a command that names none acts on: this one, or in a server
    /// hook the one its event is about.
    #[must_use]
    pub const fn target(&self) -> Option<u32> {
        match self {
            Self::Confirmed(id) => Some(*id),
            Self::Unconfirmed(why) => why.hook_subject,
            Self::None => None,
        }
    }

    /// The pane, when confirmed.
    #[must_use]
    pub const fn id(&self) -> Option<u32> {
        match self {
            Self::Confirmed(id) => Some(*id),
            Self::None | Self::Unconfirmed(_) => None,
        }
    }

    /// Why the pane the environment names is not used, when it is not.
    #[must_use]
    pub const fn unconfirmed(&self) -> Option<&Unconfirmed> {
        match self {
            Self::Unconfirmed(why) => Some(why),
            Self::None | Self::Confirmed(_) => None,
        }
    }
}

/// The pane of the server at `socket` this process runs in.
///
/// A pane of another server, by `PHUX_SOCKET`, is [`OwnPane::None`]: its id
/// means nothing here. Blocks for one exchange with the server, and works
/// inside or outside an async runtime.
#[must_use]
pub fn resolve(socket: &Path) -> OwnPane {
    let raw = std::env::var(TERMINAL_ID_ENV).ok();
    let env_socket = std::env::var_os("PHUX_SOCKET");
    let env_socket = env_socket.as_deref().map(Path::new);
    let Some(claimed) = claim(raw.as_deref(), env_socket, socket) else {
        return OwnPane::None;
    };
    let Some(id) = parse_terminal_id(claimed) else {
        return OwnPane::Unconfirmed(Unconfirmed {
            claimed: claimed.to_owned(),
            reason: "that is not a pane id".to_owned(),
            hook_subject: None,
        });
    };
    let own = i32::try_from(std::process::id()).map_or_default(lineage);
    let seen = ask(socket, id);
    let server = seen.as_ref().ok().and_then(|(server, _)| *server);
    match confirm(seen, socket, &own) {
        Ok(()) => OwnPane::Confirmed(id),
        Err(reason) => OwnPane::Unconfirmed(Unconfirmed {
            claimed: format!("@{id}"),
            reason,
            hook_subject: (in_hook() && server.is_some_and(|pid| own.contains(&pid))).then_some(id),
        }),
    }
}

/// The pane the environment names, unless `PHUX_SOCKET` puts it on another
/// server than the one at `socket`.
fn claim<'a>(raw: Option<&'a str>, env_socket: Option<&Path>, socket: &Path) -> Option<&'a str> {
    let here = env_socket
        .filter(|own| !own.as_os_str().is_empty())
        .is_none_or(|own| same_socket(own, socket));
    raw.filter(|raw| here && !raw.is_empty())
}

/// [`resolve`] on the server `PHUX_SOCKET`, or the profile, selects.
#[must_use]
pub fn resolve_ambient() -> OwnPane {
    resolve(&phux_config::socket::default_socket_path())
}

/// Who this process speaks as in mail and claims
/// ([`phux_work::caller_address`]), and the pane it could not speak as.
/// `own_pane` runs only when nothing explicit decides.
#[must_use]
pub fn caller(
    explicit: Option<&str>,
    own_pane: impl FnOnce() -> OwnPane,
) -> (String, Option<Unconfirmed>) {
    let mut unconfirmed = None;
    let address = phux_work::caller_address(explicit, || {
        let own = own_pane();
        unconfirmed = own.unconfirmed().cloned();
        own.id()
    });
    (address, unconfirmed)
}

/// Whether the environment is a server hook's. Inherited like the rest of
/// it, so only a process the server still runs is taken for one.
fn in_hook() -> bool {
    std::env::var_os("PHUX_EVENT").is_some_and(|event| !event.is_empty())
}

/// Whether the process with lineage `own` runs in the pane `seen` tells of,
/// or why that is not shown.
fn confirm(seen: Answer, socket: &Path, own: &[i32]) -> Result<(), String> {
    let root = pane_process(seen, socket)?;
    if own.contains(&root)
        || tmux_clients(own)
            .iter()
            .any(|pid| lineage(*pid).contains(&root))
    {
        return Ok(());
    }
    Err(
        "this process is not running in it: it left the pane, inherited the \
         variable elsewhere, or is a hook told which pane its event is about"
            .to_owned(),
    )
}

/// The pid of the pane's process in the server's answer.
fn pane_process(seen: Answer, socket: &Path) -> Result<i32, String> {
    let (peer, process) =
        seen.map_err(|err| format!("its server at {} did not say: {err}", socket.display()))?;
    // Linux reports a peer outside this pid namespace as 0. Pids from there
    // name nothing here.
    if peer == Some(0) {
        return Err("this process is in a container, where the pane's cannot be seen".to_owned());
    }
    process
        .filter(|process| process.exit.is_none())
        .and_then(|process| process.child)
        .map(|child| child.pid)
        .ok_or_else(|| {
            format!(
                "the server at {} reports no process running in it",
                socket.display()
            )
        })
}

/// The server's pid, and what it says of the pane's process.
type Seen = (Option<i32>, Option<TerminalProcessState>);
type Answer = Result<Seen, AttachError>;

/// The server's pid and what it knows about pane `id`'s process, on a thread
/// of its own: callers are both sync and async, and a wedged server must not
/// hold them past [`DEADLINE`].
fn ask(socket: &Path, id: u32) -> Answer {
    let timed_out = || AttachError::Io(std::io::ErrorKind::TimedOut.into());
    let socket = socket.to_owned();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(AttachError::Io)?
            .block_on(async {
                tokio::time::timeout(DEADLINE, exchange(&socket, id))
                    .await
                    .unwrap_or_else(|_| Err(timed_out()))
            })
    })
    .join()
    .unwrap_or_else(|_| Err(AttachError::Protocol("the check failed".to_owned())))
}

async fn exchange(socket: &Path, id: u32) -> Answer {
    loop {
        match exchange_once(socket, id).await {
            Err(err) if hung_up(&err) => tokio::time::sleep(RETRY_PAUSE).await,
            answer => return answer,
        }
    }
}

async fn exchange_once(socket: &Path, id: u32) -> Answer {
    let mut conn = Connection::connect(socket).await?;
    let peer = conn.peer_pid();
    let pane = ResourceId::local(id);
    let process =
        crate::resource::show::terminal_process(&mut conn, &pane, &mut Vec::new()).await?;
    Ok((peer, process))
}

/// The server closed on us rather than refusing or being absent.
fn hung_up(err: &AttachError) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionReset, UnexpectedEof};
    match err {
        AttachError::Disconnected => true,
        AttachError::Io(err) => matches!(err.kind(), BrokenPipe | ConnectionReset | UnexpectedEof),
        _ => false,
    }
}

/// The tmux clients showing the tmux pane this process is in.
///
/// A tmux server is a daemon, so nothing in it descends from the phux pane
/// it is used in, but the client drawing it does. Empty outside tmux, and
/// for a process that left its tmux pane too.
fn tmux_clients(own: &[i32]) -> Vec<i32> {
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let (Some(_), Some(pane)) = (set("TMUX"), set("TMUX_PANE")) else {
        return Vec::new();
    };
    let listed = std::process::Command::new("tmux")
        .args(["display-message", "-p", "-t", &pane, "#{pane_pid}", ";"])
        .args(["list-clients", "-t", &pane, "-F", "#{client_pid}"])
        .stdin(std::process::Stdio::null())
        .output();
    let Ok(listed) = listed.map(|out| String::from_utf8_lossy(&out.stdout).into_owned()) else {
        return Vec::new();
    };
    shown_by(&listed, own)
}

/// The client pids after the pane pid in `listed`, when that pane pid is in
/// `own`.
fn shown_by(listed: &str, own: &[i32]) -> Vec<i32> {
    let mut pids = listed.lines().map(|line| line.trim().parse::<i32>().ok());
    let in_pane = pids.next().flatten().is_some_and(|pid| own.contains(&pid));
    pids.flatten().filter(|_| in_pane).collect()
}

#[cfg(test)]
mod tests {
    use phux_core::process::{ExitOutcome, ProcessExit, ProcessIdentity};

    use super::*;

    #[test]
    fn a_pane_of_another_server_is_no_claim_here() -> std::io::Result<()> {
        let dir = tempfile::TempDir::new()?;
        let a = dir.path().join("a.sock");
        let b = dir.path().join("b.sock");
        std::fs::write(&a, b"")?;
        let link = dir.path().join("a-link.sock");
        std::os::unix::fs::symlink(&a, &link)?;
        for own in [Some(&*a), Some(&*link), Some(Path::new("")), None] {
            assert_eq!(claim(Some("5"), own, &a), Some("5"), "{own:?}");
        }
        assert_eq!(claim(Some("5"), Some(&a), &b), None);
        assert_eq!(claim(Some(""), Some(&a), &a), None);
        assert_eq!(claim(None, Some(&a), &a), None);
        Ok(())
    }

    #[test]
    fn a_tmux_client_counts_only_for_a_process_still_in_its_tmux_pane() {
        assert_eq!(shown_by("40\n7\n8\n", &[90, 40]), [7, 8]);
        assert!(shown_by("40\n7\n", &[90, 41]).is_empty());
        assert!(shown_by("40\n", &[40]).is_empty());
        assert!(shown_by("", &[40]).is_empty() && shown_by("no server\n7\n", &[7]).is_empty());
    }

    /// The pane's process is pid 40 throughout.
    fn seen(peer: i32, exit: Option<ProcessExit>) -> Seen {
        let child = Some(ProcessIdentity {
            pid: 40,
            start_ms: None,
        });
        let process = TerminalProcessState {
            child,
            exit,
            ..Default::default()
        };
        (Some(peer), Some(process))
    }

    /// The case that started this: Pi Roam's server, started in a pane, runs
    /// under pid 1 in its own session, and its agents under it. The same on
    /// every platform: `lineage` is all the rule sees.
    #[test]
    fn a_daemon_and_its_children_are_not_the_pane_that_started_it() {
        let socket = Path::new("/s");
        let check = |own: &[i32]| confirm(Ok(seen(9, None)), socket, own);
        // A shell under a tool runner under the daemon 52.
        let reason = check(&[68, 72, 52, 68]).unwrap_err();
        assert!(reason.contains("not running in it"), "{reason}");
        assert!(check(&[52, 52]).is_err() && check(&[]).is_err());
        // A descendant, in its own session or not; an orphan in the pane's.
        for own in [&[68, 72, 40, 9, 68][..], &[68, 40, 9, 40], &[68, 40]] {
            assert_eq!(check(own), Ok(()), "{own:?}");
        }
    }

    #[test]
    fn a_pane_that_cannot_be_seen_confirms_nothing() {
        let socket = Path::new("/s");
        let own = [68, 40];
        let ended = ProcessExit::observed(ExitOutcome::exited(0), None);
        for (seen, says) in [
            (Ok(seen(0, None)), "container"),
            (Ok(seen(9, Some(ended))), "no process running"),
            (Ok((Some(9), None)), "no process running"),
            (Err(AttachError::Disconnected), "did not say"),
        ] {
            let reason = confirm(seen, socket, &own).unwrap_err();
            assert!(reason.contains(says), "{reason}");
        }
    }

    #[test]
    fn an_absent_server_is_a_reason_and_not_a_wait() -> std::io::Result<()> {
        let started = std::time::Instant::now();
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("none.sock");
        let reason = confirm(ask(&socket, 5), &socket, &[]).unwrap_err();
        assert!(reason.contains("did not say"), "{reason}");
        assert!(started.elapsed() < DEADLINE, "{:?}", started.elapsed());
        Ok(())
    }

    #[test]
    fn the_explanation_names_the_variable_the_pane_and_the_reason() {
        let why = Unconfirmed {
            claimed: "@5".to_owned(),
            reason: "it left".to_owned(),
            hook_subject: None,
        };
        assert_eq!(
            why.to_string(),
            "PHUX_TERMINAL_ID names pane @5, but it left"
        );
        let own = OwnPane::Unconfirmed(why.clone());
        assert_eq!((own.id(), own.unconfirmed()), (None, Some(&why)));
        let pane = OwnPane::Confirmed(5);
        assert_eq!((pane.id(), pane.target()), (Some(5), Some(5)));
        // A hook acts on its event's pane without being it.
        let hook = OwnPane::Unconfirmed(Unconfirmed {
            hook_subject: Some(5),
            ..why
        });
        assert_eq!((hook.id(), hook.target()), (None, Some(5)));
    }
}

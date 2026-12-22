//! The check behind [`super::resolve`]: the pane's process against this
//! process's ancestors.

use std::path::Path;
use std::time::Duration;

use phux_core::process::TerminalProcessState;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode};
use phux_resource::proc_query::{lineage, process_parent};

use super::{Doubt, OwnPane, tmux};
use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// How long the whole check may take, the server and tmux together. An agent
/// hook has 5 s for everything it does.
pub(super) const DEADLINE: Duration = Duration::from_secs(2);
/// Pause before asking again a server that hung up mid-exchange, as one does
/// when it re-executes itself for an upgrade.
const RETRY_PAUSE: Duration = Duration::from_millis(200);

/// This process and its ancestors, then its session leader.
#[derive(Debug)]
pub(super) struct Own {
    pub(super) pids: Vec<i32>,
    /// The walk reached init, so an ancestor that is not listed is none.
    pub(super) complete: bool,
}

impl Own {
    fn read() -> Self {
        let pids = i32::try_from(std::process::id()).map_or_default(lineage);
        let oldest = pids.len().checked_sub(2).and_then(|at| pids.get(at));
        let complete = oldest
            .and_then(|pid| process_parent(*pid))
            .is_some_and(|parent| parent <= 1);
        Self { pids, complete }
    }

    pub(super) fn has(&self, pid: i32) -> bool {
        self.pids.contains(&pid)
    }
}

/// What the check found.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// This process runs in the pane.
    Here,
    /// It does not.
    Not(String),
    /// It could not be told.
    Unknown(String),
}

/// Check pane `id` on a thread of its own: callers are both sync and async,
/// and neither a wedged server nor a stuck tmux may hold them past
/// [`DEADLINE`].
pub(super) fn run(socket: &Path, id: u32) -> OwnPane {
    let at = socket.to_owned();
    let checked = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|runtime| {
                runtime.block_on(async {
                    tokio::time::timeout(DEADLINE, check(&at, id))
                        .await
                        .unwrap_or_else(|_| {
                            (Found::Unknown(format!("no answer in {DEADLINE:?}")), false)
                        })
                })
            })
    })
    .join();
    let (found, hook) = match checked {
        Ok(Ok(found)) => found,
        Ok(Err(err)) => (Found::Unknown(err.to_string()), false),
        Err(_) => (Found::Unknown("the check failed".to_owned()), false),
    };
    let doubt = |disproved, reason| {
        OwnPane::Doubted(Doubt {
            claimed: format!("@{id}"),
            id: Some(id),
            disproved,
            reason,
            hook,
        })
    };
    match found {
        Found::Here => OwnPane::Confirmed(id),
        Found::Not(reason) => doubt(true, reason),
        Found::Unknown(reason) => doubt(false, reason),
    }
}

/// What was found, and whether this is a hook the pane's server runs.
async fn check(socket: &Path, id: u32) -> (Found, bool) {
    let own = Own::read();
    let seen = exchange(socket, id).await;
    let server = seen.as_ref().ok().and_then(|seen| seen.server);
    let hook = in_hook() && server.is_some_and(|pid| own.has(pid));
    let root = match pane_process(seen) {
        Ok(root) => root,
        Err(found) => return (found, hook),
    };
    if own.has(root) {
        return (Found::Here, hook);
    }
    let clients = match tmux::clients(&own).await {
        Ok(clients) => clients,
        Err(reason) => return (Found::Unknown(reason), hook),
    };
    let shown = clients.iter().any(|pid| lineage(*pid).contains(&root));
    (elsewhere(&own, shown), hook)
}

/// Whether the environment is a server hook's. Inherited like the rest of
/// it, so only a process the server still runs is taken for one.
fn in_hook() -> bool {
    std::env::var_os("PHUX_EVENT").is_some_and(|event| !event.is_empty())
}

/// The finding for a process the pane's own is no ancestor of. `shown`: a
/// tmux client in the pane shows it.
pub(super) fn elsewhere(own: &Own, shown: bool) -> Found {
    if shown {
        return Found::Here;
    }
    if !own.complete {
        return Found::Unknown("not all of its parent processes can be read".to_owned());
    }
    Found::Not(
        "this process is not running in it: it left the pane, inherited the variable \
         elsewhere, or is a hook told which pane its event is about"
            .to_owned(),
    )
}

/// What the server says of the pane.
#[derive(Debug)]
pub(super) struct Seen {
    /// The server's pid, from the socket's peer credentials.
    pub(super) server: Option<i32>,
    pub(super) pane: Pane,
}

#[derive(Debug)]
pub(super) enum Pane {
    /// The server has no such pane.
    Gone,
    /// Its process facts, unless the server did not give them.
    Known(Option<TerminalProcessState>),
}

/// The pid of the pane's process, or what its absence says.
pub(super) fn pane_process(seen: Result<Seen, AttachError>) -> Result<i32, Found> {
    let seen = seen.map_err(|err| Found::Unknown(format!("its server did not say: {err}")))?;
    // Linux reports a peer outside this pid namespace as 0: a container, or
    // the sandbox an agent runs its commands in. Pids name nothing across it.
    if seen.server == Some(0) {
        return Err(Found::Unknown(
            "it is in a sandbox or container that hides the pane's processes".to_owned(),
        ));
    }
    let process = match seen.pane {
        Pane::Gone => return Err(Found::Not("its server has no such pane".to_owned())),
        Pane::Known(process) => process,
    };
    let unsaid = || Found::Unknown("its server does not say what runs in it".to_owned());
    let process = process.ok_or_else(unsaid)?;
    if process.exit.is_some() {
        return Err(Found::Not("the pane's program has ended".to_owned()));
    }
    Ok(process.child.ok_or_else(unsaid)?.pid)
}

async fn exchange(socket: &Path, id: u32) -> Result<Seen, AttachError> {
    loop {
        match ask(socket, id).await {
            Err(err) if hung_up(&err) => tokio::time::sleep(RETRY_PAUSE).await,
            answer => return answer,
        }
    }
}

async fn ask(socket: &Path, id: u32) -> Result<Seen, AttachError> {
    let mut conn = Connection::connect(socket).await?;
    let server = conn.peer_pid();
    let command = Command::GetTerminalState {
        terminal_id: ResourceId::local(id),
        include_scrollback: false,
        max_scrollback_lines: 0,
    };
    let (result, _) = conn.request(1, command).await?.into_parts();
    let pane = match result {
        CommandResult::OkWith(CommandValue::Json(json)) => {
            Pane::Known(crate::resource::show::parse_process(&json))
        }
        CommandResult::Error {
            code: ErrorCode::TerminalNotFound,
            ..
        } => Pane::Gone,
        _ => Pane::Known(None),
    };
    Ok(Seen { server, pane })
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

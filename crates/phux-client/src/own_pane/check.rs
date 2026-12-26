//! The check behind [`super::resolve`]: the pane's process against this
//! process's ancestors.

use std::path::Path;
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, Scope, WHOAMI_KEY,
};
use phux_resource::proc_query::{Ancestry, ancestry, lineage};
use serde_json::Value;

use super::{Certainty, Doubt, OwnPane, tmux};
use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// How long the whole check may take, the server and tmux together. An agent
/// hook has 5 s for everything it does.
pub(super) const DEADLINE: Duration = Duration::from_secs(2);
/// Pause before asking again a server that hung up mid-exchange, as one does
/// when it re-executes itself for an upgrade.
const RETRY_PAUSE: Duration = Duration::from_millis(200);

/// What the check found.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// This process runs in the pane.
    Here,
    /// It does not.
    Not(String),
    /// It could not be told.
    Unknown(String),
    /// It cannot be told from here.
    Hidden,
}

/// The ancestry of a process that has none to read.
const NOBODY: Ancestry = Ancestry {
    pids: Vec::new(),
    complete: false,
};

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
    let doubt = |certainty, reason| {
        OwnPane::Doubted(Doubt {
            claimed: format!("@{id}"),
            id: Some(id),
            certainty,
            reason,
            hook,
        })
    };
    match found {
        Found::Here => OwnPane::Confirmed(id),
        Found::Not(reason) => doubt(Certainty::Disproved, reason),
        Found::Unknown(reason) => doubt(Certainty::Unknown, reason),
        Found::Hidden => doubt(
            Certainty::Hidden,
            "it is in a sandbox or container that hides the pane's processes".to_owned(),
        ),
    }
}

/// What was found, and whether this is a hook the pane's server runs.
async fn check(socket: &Path, id: u32) -> (Found, bool) {
    let own = i32::try_from(std::process::id()).map_or(NOBODY, ancestry);
    let seen = exchange(socket, id).await;
    let server = seen.as_ref().ok().and_then(|seen| seen.server);
    let hook = in_hook() && server.is_some_and(|pid| own.pids.contains(&pid));
    let root = match pane_process(seen, id, tmux::named()) {
        Ok(root) => root,
        Err(found) => return (found, hook),
    };
    if own.pids.contains(&root) {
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

const NOT_HERE: &str = "this process is not running in it: it left the pane, inherited the \
                        variable elsewhere, or is a hook told which pane its event is about";

/// The finding for a process the pane's own is no ancestor of. `shown`: a
/// tmux client in the pane shows it.
pub(super) fn elsewhere(own: &Ancestry, shown: bool) -> Found {
    if shown {
        return Found::Here;
    }
    if !own.complete {
        return Found::Unknown("not all of its parent processes can be read".to_owned());
    }
    Found::Not(NOT_HERE.to_owned())
}

/// What the server says of the pane.
#[derive(Debug)]
pub(super) struct Seen {
    /// The server's pid, from the socket's peer credentials.
    pub(super) server: Option<i32>,
    pub(super) pane: Pane,
    /// The pane's process cannot be looked for from here.
    pub(super) hidden: bool,
    /// When [`Self::hidden`], the `peer_pane` of its whoami record. `None`
    /// from a server that does not say, as one older than the field.
    pub(super) says: Option<Value>,
}

#[derive(Debug)]
pub(super) enum Pane {
    /// The server has no such pane.
    Gone,
    /// Its program has ended.
    Ended,
    /// The pid of its program, unless the server did not say.
    Runs(Option<i32>),
}

/// The pid of pane `id`'s process, or what its absence says. `in_tmux`: the
/// environment names a tmux pane, which only this side could look into.
pub(super) fn pane_process(
    seen: Result<Seen, AttachError>,
    id: u32,
    in_tmux: bool,
) -> Result<i32, Found> {
    let seen = seen.map_err(|err| Found::Unknown(format!("its server did not say: {err}")))?;
    let root = match seen.pane {
        Pane::Gone => Err(Found::Not("its server has no such pane".to_owned())),
        Pane::Ended => Err(Found::Not("the pane's program has ended".to_owned())),
        Pane::Runs(pid) => {
            pid.ok_or_else(|| Found::Unknown("its server does not say what runs in it".to_owned()))
        }
    }?;
    if !seen.hidden {
        return Ok(root);
    }
    Err(match seen.says {
        Some(Value::String(pane)) if pane == format!("@{id}") => Found::Here,
        Some(Value::String(_)) => Found::Not(NOT_HERE.to_owned()),
        Some(Value::Null) if !in_tmux => Found::Not(NOT_HERE.to_owned()),
        _ => Found::Hidden,
    })
}

/// Whether the pane's process `root` is out of sight. Linux reports a server outside this pid namespace as 0: a container, or the
/// sandbox an agent runs its commands in. Pids name nothing across it.
pub(super) fn out_of_sight(server: Option<i32>, root: i32) -> bool {
    use rustix::process::{Pid, test_kill_process};
    server == Some(0)
        || Pid::from_raw(root)
            .is_some_and(|root| test_kill_process(root) == Err(rustix::io::Errno::SRCH))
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
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket) {
        return super::two::ask(socket, id).await;
    }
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
            match crate::resource::show::parse_process(&json) {
                Some(process) if process.exit.is_some() => Pane::Ended,
                process => Pane::Runs(process.and_then(|process| Some(process.child?.pid))),
            }
        }
        CommandResult::Error {
            code: ErrorCode::TerminalNotFound,
            ..
        } => Pane::Gone,
        _ => Pane::Runs(None),
    };
    let hidden = matches!(pane, Pane::Runs(Some(root)) if out_of_sight(server, root));
    let says = if hidden {
        peer_pane(&mut conn).await?
    } else {
        None
    };
    Ok(Seen {
        server,
        pane,
        hidden,
        says,
    })
}

/// Which pane the server sees this process in, when it says.
async fn peer_pane(conn: &mut Connection) -> Result<Option<Value>, AttachError> {
    let (answer, _) = conn
        .request_metadata(2, Scope::Global, WHOAMI_KEY.to_owned())
        .await?
        .into_parts();
    let record = answer.ok().flatten();
    let record = record.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    Ok(record.and_then(|record| record.get("peer_pane").cloned()))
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

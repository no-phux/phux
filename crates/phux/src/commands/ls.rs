use std::collections::HashMap;
use std::process::ExitCode;

use phux_client::org::OrgInventory;
use phux_client::resource;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

mod all_hosts;
mod glance_rows;
mod lines;
mod quiet;
mod session_view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_glance;

use all_hosts::render_listing;
pub(crate) use all_hosts::{local_hostname, run_ls_all};
use glance_rows::with_hosts;
pub(crate) use lines::clients_cell;
use lines::local_session_rows;

use crate::human::{Row, Table};

/// How deep `phux ls` reads (`docs/reference/cli.md#phux-ls`): the glance by
/// default, one session's panes with `SESSION`, and keys, revisions, and
/// runs with `-l`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Depth {
    /// List this session's panes instead of every session.
    pub session: Option<String>,
    /// Add keys, lifetimes, tabs, and runs; never collapse.
    pub detail: bool,
}

impl Depth {
    /// The depth `phux ls [SESSION] [-l]` asks for.
    pub(crate) const fn of(session: Option<String>, detail: bool) -> Self {
        Self { session, detail }
    }

    /// Whether the text needs each pane's agent record. The detail
    /// listing of every session prints none, so it skips the reads.
    const fn reads_agents(&self) -> bool {
        self.session.is_some() || !self.detail
    }
}

/// First request id for the agent-record reads, clear of the listing's
/// `GET_STATE`, layout, and organization reads.
const AGENT_READ_FIRST_REQUEST_ID: u32 = 0x8000_0000;

/// `--process` answers by canonical selector (see [`read_processes`]).
type Processes = HashMap<String, Option<phux_core::process::TerminalProcessState>>;

/// `phux ls` — list sessions via `GET_STATE`; never auto-starts a server.
/// `--json` emits the stable [`SessionListJson`], complete at
/// every depth. A partial listing from a degraded hub still exits 0,
/// reporting the gap on stderr or in the `unreachable` list (see
/// [`partial`]).
pub(crate) fn run(args: crate::commands::LsArgs, socket: Option<std::path::PathBuf>) -> ExitCode {
    let json = args.json.json;
    let quiet = args.quiet;
    if args.all {
        return run_ls_all(json, quiet, socket);
    }
    let depth = &Depth::of(args.session, args.detail);
    let (rt, target) = match args.remote.with_socket(socket).prepare("ls", json) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let listing = rt.block_on(async {
        let mut conn = target.connect().await?;
        // The glance prints no tab counts, so it skips their reads.
        let view = if json || depth.detail {
            phux_client::session_list::listing_view(&mut conn).await?
        } else {
            phux_client::session_list::glance_view(&mut conn).await?
        };
        let resumes = if !json && depth.detail {
            crate::commands::program_resume::fetch(&mut conn).await
        } else {
            std::collections::BTreeMap::new()
        };
        let agents = if json || quiet || !depth.reads_agents() {
            HashMap::new()
        } else {
            let panes = agent_panes(view.snapshot(), depth.session.as_deref());
            // The listing already warns about a partial view; a record a
            // degraded hub could not read only leaves its agent unnamed.
            phux_client::agent_record::fetch_index_on(
                &mut conn,
                &panes,
                AGENT_READ_FIRST_REQUEST_ID,
                &mut Vec::new(),
            )
            .await
        };
        let processes = if args.process {
            read_processes(&mut conn, view.snapshot(), depth.session.as_deref()).await?
        } else {
            HashMap::new()
        };
        drop(conn);
        Ok::<_, phux_client::attach::AttachError>((view, agents, resumes, processes))
    });
    match listing {
        Ok((view, _, _, _)) if quiet => print_quiet(&view, depth.session.as_deref()),
        Ok((view, agents, resumes, processes)) => {
            render_listing(json, depth, view, &agents, &resumes, processes)
        }
        Err(err) => target.report_unreachable(json, &err, "ls"),
    }
}

/// `phux ls -q [SESSION]`: names only; a partial view still warns on
/// stderr.
fn print_quiet(view: &phux_client::state::StateView, session: Option<&str>) -> ExitCode {
    let code = match quiet::quiet_lines(view.snapshot(), view.organization(), session) {
        Ok(lines) => quiet::print(&lines),
        Err(code) => code,
    };
    crate::commands::partial::warn_partial_view("ls", view.degradation());
    code
}

/// Whether stdout is a terminal: the glance collapses quiet sessions only
/// there, so a pipe sees every session.
fn stdout_is_terminal() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stdout())
}

/// The panes whose agent records the text needs: one session's, or
/// every local one.
fn agent_panes(snapshot: &SessionSnapshot, session: Option<&str>) -> Vec<ResourceId> {
    let session = session.and_then(|name| snapshot.sessions.iter().find(|s| s.name == name));
    session.map_or_else(
        || {
            resource::terminals(snapshot)
                .filter(|pane| pane.id.is_local())
                .map(|pane| pane.id.clone())
                .collect()
        },
        |session| {
            resource::terminals_in(snapshot, session.id)
                .map(|pane| pane.id.clone())
                .collect()
        },
    )
}

/// `--process`: each listed Terminal's process facet, keyed by its
/// canonical selector, `None` where the server could not read it.
async fn read_processes(
    conn: &mut phux_client::attach::connection::Connection,
    snapshot: &SessionSnapshot,
    session: Option<&str>,
) -> Result<Processes, phux_client::attach::AttachError> {
    let session = session.and_then(|name| snapshot.sessions.iter().find(|s| s.name == name));
    let panes: Vec<ResourceId> = session.map_or_else(
        || {
            resource::terminals(snapshot)
                .map(|pane| pane.id.clone())
                .collect()
        },
        |session| {
            resource::terminals_in(snapshot, session.id)
                .map(|pane| pane.id.clone())
                .collect()
        },
    );
    let mut processes = Processes::new();
    // ponytail: one GET_TERMINAL_STATE round trip per pane (it also builds
    // the screen); a batched process read would need a wire command.
    for pane in panes {
        let process = resource::show::terminal_process(conn, &pane, &mut Vec::new()).await?;
        processes.insert(phux_client::selector::format_terminal_id(&pane), process);
    }
    Ok(processes)
}

/// The empty listing, in the `phux host ls` mold: say what is missing,
/// then name the exact next commands. Stdout (it answers the question asked)
/// and exit 0 (an empty enumeration is a true answer, not a failure — the
/// non-zero case is *no server*, which never reaches this).
const EMPTY_STATE: [&str; 2] = [
    "No sessions.",
    "Start one with `phux` (attaches, auto-starting a server), or `phux new NAME -- CMD`.",
];

/// Render the `-l` session table, one row per session, followed by
/// satellite panes that cannot be joined to hub-local sessions. An empty
/// server prints [`EMPTY_STATE`] instead of nothing.
pub(crate) fn print_sessions(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    resumes: &std::collections::BTreeMap<String, crate::commands::program_resume::ResumeLine>,
) {
    print_table(
        lines::detail_table(),
        session_rows(snapshot, organization, resumes),
    );
}

/// Print `rows` under `table`'s headers, or [`EMPTY_STATE`] when there are
/// none.
fn print_table(mut table: Table, rows: Vec<Row>) {
    if rows.is_empty() {
        for line in EMPTY_STATE {
            outln!("{line}");
        }
        return;
    }
    table.extend(rows);
    table.print();
}

/// The `phux ls -l` body: name-sorted session rows with panes, tabs,
/// lifetime, and key, each followed by its panes' agent sessions, then
/// satellite panes. Empty exactly when there is nothing to list
/// ([`EMPTY_STATE`]). A hub reporting a host inventory renders grouped by
/// host. `organization` supplies each session's lifetime and execution
/// counts when the server reports them.
fn session_rows(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    resumes: &std::collections::BTreeMap<String, crate::commands::program_resume::ResumeLine>,
) -> Vec<Row> {
    with_hosts(
        snapshot,
        local_session_rows(snapshot, organization, resumes),
    )
}

/// [`session_rows`] rendered under the `-l` headers, for tests.
#[cfg(test)]
fn session_lines(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    resumes: &std::collections::BTreeMap<String, crate::commands::program_resume::ResumeLine>,
) -> Vec<String> {
    let mut table = lines::detail_table();
    table.extend(session_rows(snapshot, organization, resumes));
    table.lines()
}

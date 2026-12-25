use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::layout::SplitDir;
use phux_client::spatial::Direction;
use phux_config::socket::default_socket_path;
use phux_protocol::ids::{GroupId, IdempotencyKey, ResourceId, SatelliteHost};
use phux_protocol::wire::frame::{FrameKind, SpawnError, SpawnResource, SpawnResult};

use crate::commands::attach::far;
use crate::commands::json_err::codes;
use crate::commands::{SpawnSplit, cli_runtime, json_err, parse_target, partial};
use crate::exit_codes::EXIT_USAGE;
use phux_client::agent_session_record::{AgentSessionRecord, spawn_with_agent_session_on};
use phux_client::spawn::{PlacedSpawn, PlacedSpawnError};

/// What `phux spawn` asks the server to keep for it: the pane after its
/// process exits (`--retain`, ADR-0124), and the answer to a retry
/// (`--idempotency-key`, ADR-0126).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SpawnDurability {
    /// `--retain[=DURATION]`; `Some(0)` asks for the server's default.
    pub(crate) retain_secs: Option<u32>,
    /// `--idempotency-key`, already parsed.
    pub(crate) idempotency_key: Option<IdempotencyKey>,
}

impl SpawnDurability {
    /// The spawn fields that carry it, or `None` for a plain spawn, which
    /// keeps the bytes a server without either feature always received.
    fn resource(self) -> Option<Box<SpawnResource>> {
        (self.retain_secs.is_some() || self.idempotency_key.is_some()).then(|| {
            Box::new(
                SpawnResource::default()
                    .with_retain_secs(self.retain_secs)
                    .with_idempotency_key(self.idempotency_key),
            )
        })
    }
}

/// What the new pane runs: `argv` (the default shell when empty), and
/// whether it is an application helper (`--app`), whose documents the
/// spawn waits for and reports.
#[derive(Debug, Default)]
pub(crate) struct SpawnCommand {
    pub(crate) app: bool,
    pub(crate) argv: Vec<String>,
}

/// How long `phux spawn --app` waits for the app's documents.
const APP_DOCUMENTS_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Parse an `--idempotency-key` argument, reporting a malformed one as a
/// usage error before any connection.
pub(crate) fn parse_key_arg(
    raw: Option<&str>,
    json: bool,
) -> Result<Option<IdempotencyKey>, ExitCode> {
    raw.map(phux_client::spawn::parse_idempotency_key)
        .transpose()
        .map_err(|err| {
            json_err::Refusal::new(
                codes::INVALID_IDEMPOTENCY_KEY,
                err.to_string(),
                "generate one with `openssl rand -hex 16` and reuse it on every retry \
                     of the same request",
                EXIT_USAGE,
            )
            .emit(json)
        })
}

/// `phux spawn` creates a Terminal without attaching or auto-starting a
/// server. Use `RESOURCE_CREATE` with placement or `SPAWN_RESOURCE` without it.
/// `--satellite NAME` routes the spawn through a hub (refused on a non-hub or
/// for an unknown name). `--json` stdout is only
/// `{"terminal_id": N, "satellite": "NAME" | null}`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_spawn(
    satellite: Option<String>,
    target: Option<String>,
    session: Option<String>,
    split: SpawnSplit,
    ratio: f32,
    cwd: Option<String>,
    json: bool,
    socket: Option<PathBuf>,
    command: SpawnCommand,
    durability: SpawnDurability,
    parent: Option<u32>,
) -> ExitCode {
    let SpawnCommand { app, argv: command } = command;
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let request_id = 1u32;
    // A child with no other placement joins the pane it was started from.
    let owner_terminal = parent
        .filter(|_| target.is_none() && satellite.is_none() && session.is_none())
        .and_then(|parent| owner_pane(&socket_path, parent));
    let frame = FrameKind::SpawnResource {
        request_id,
        // v0.1 servers expose the single default group.
        group: GroupId::new(1),
        command: if command.is_empty() {
            None
        } else {
            Some(command)
        },
        cwd,
        env: None,
        term: None,
        satellite: satellite.map(SatelliteHost::new),
        owner_terminal,
        agent_session: None,
        // phux-a5xj: a headless `phux spawn` has no viewport and owns no
        // layout, so it has nothing honest to name here. The server starts
        // the pane at the size of the session's view in use.
        initial_size: None,
        resource: durability.resource(),
    };
    let result = match (target, session) {
        (Some(target), _) => dispatch_spawn_placed(
            &socket_path,
            frame,
            request_id,
            "spawn",
            &target,
            split,
            ratio,
            None,
            json,
        ),
        (None, Some(session)) => dispatch_spawn_in_session(&socket_path, frame, &session, json),
        (None, None) => dispatch_spawn(&socket_path, &frame, "spawn", None, json),
    };
    if let (Ok(SpawnResult::Ok(child)), Some(parent)) = (&result, parent) {
        record_parent(&socket_path, child, parent);
    }
    match result {
        Ok(SpawnResult::Ok(terminal_id)) if app => print_app(&socket_path, &terminal_id, json),
        Ok(SpawnResult::Ok(terminal_id)) => print_spawned(&terminal_id, false, json),
        // A keyed retry inside the server's horizon: the first spawn's pane,
        // already placed by that spawn, so nothing is placed again.
        Ok(SpawnResult::Replayed { id, .. }) => print_spawned(&id, true, json),
        Ok(SpawnResult::Err(SpawnError::IdempotencyConflict)) => json_err::Refusal::new(
            codes::IDEMPOTENCY_CONFLICT,
            "the idempotency key was already used for a different spawn; nothing was spawned",
            "reuse a key only to retry the identical spawn; draw a fresh key for a new one",
            EXIT_USAGE,
        )
        .emit(json),
        Ok(other) => report_spawn_failure(json, &other),
        Err(code) => code,
    }
}

/// Pane `id` as the new pane's owner ([`phux_client::spawn::owner_pane`]). An
/// unreachable server is the spawn's to report.
pub(crate) fn owner_pane(socket_path: &Path, id: u32) -> Option<ResourceId> {
    let owner = phux_client::spawn::owner_pane(socket_path, id);
    cli_runtime().ok()?.block_on(owner).ok().flatten()
}

/// Name `parent` as the new pane's `phux.parent/v1`. The pane exists either
/// way, so a failure only warns.
fn record_parent(socket_path: &Path, child: &ResourceId, parent: u32) {
    let recorded = cli_runtime().is_ok_and(|rt| {
        rt.block_on(phux_client::spawn::record_parent(
            socket_path,
            child,
            parent,
        ))
        .unwrap_or(false)
    });
    if !recorded {
        warn!("could not record @{parent} as the parent of the new pane");
    }
}

/// `--parent PANE`: `@N` or `N`, or `none`. Omitted, `own`: the pane this
/// runs in.
fn parse_parent(raw: Option<&str>, own: Option<u32>) -> Result<Option<u32>, String> {
    match raw {
        None => Ok(own),
        Some("none") => Ok(None),
        Some(text) => (text.strip_prefix('@').unwrap_or(text).parse::<u32>().ok())
            .filter(|id| *id != 0)
            .map(Some)
            .ok_or_else(|| format!("`--parent {text}` is not a pane id like @7, or `none`")),
    }
}

/// Send a `SPAWN_RESOURCE` and return its `RESOURCE_SPAWNED`, shared by
/// `phux spawn` and `phux launch`. The round trip (with the optional
/// agent-session write and its rollback) is
/// [`phux_client::agent_session_record::spawn_with_agent_session_on`]; the
/// correlation id is read from `frame`. A connect failure is reported (as JSON
/// under `json`) and returned in `Err`.
pub(crate) fn dispatch_spawn(
    socket_path: &Path,
    frame: &FrameKind,
    verb: &str,
    agent_session: Option<&AgentSessionRecord>,
    json: bool,
) -> Result<SpawnResult, ExitCode> {
    let rt = cli_runtime()?;
    rt.block_on(spawn_with_agent_session_on(
        socket_path,
        frame,
        agent_session,
    ))
    .map_err(|err| json_err::report_no_server(json, &err, socket_path, verb))
}

/// Resolve an explicit anchor and atomically create and place a Terminal.
#[allow(
    clippy::too_many_arguments,
    reason = "shared spawn placement keeps the complete CLI operation explicit"
)]
pub(crate) fn dispatch_spawn_placed(
    socket_path: &Path,
    frame: FrameKind,
    request_id: u32,
    verb: &str,
    target_text: &str,
    split: SpawnSplit,
    ratio: f32,
    agent_session: Option<&AgentSessionRecord>,
    json: bool,
) -> Result<SpawnResult, ExitCode> {
    let report = |err| report_placement_error(&err, socket_path, verb, target_text, json);
    let spawn = PlacedSpawn::from_spawn_frame(frame, split_dir(split), ratio, agent_session)
        .map_err(report)?;
    let selector = parse_target(Some(target_text)).map_err(|refusal| refusal.emit(json))?;
    let (result, degradation) = cli_runtime()?
        .block_on(spawn.run(socket_path, &selector, request_id))
        .map_err(report)?;
    if !json {
        for notice in degradation.notices() {
            warn!("{}", phux_client::state::partial_view_warning(verb, notice));
        }
    }
    Ok(result)
}

fn dispatch_spawn_in_session(
    socket: &Path,
    frame: FrameKind,
    session: &str,
    json: bool,
) -> Result<SpawnResult, ExitCode> {
    cli_runtime()?
        .block_on(PlacedSpawn::run_in_session(frame, socket, session, 1))
        .map_err(|err| report_placement_error(&err, socket, "spawn", session, json))
}

pub(crate) fn report_placement_error(
    err: &PlacedSpawnError,
    socket: &Path,
    verb: &str,
    target: &str,
    json: bool,
) -> ExitCode {
    if let PlacedSpawnError::Attach(err) = err {
        return json_err::report_no_server(json, err, socket, verb);
    }
    let (refusal, exit) = err.refusal(target);
    match err {
        PlacedSpawnError::Miss(miss) => partial::explained(refusal, exit, miss.why.clone()),
        _ => json_err::Refusal::from_error(refusal, exit),
    }
    .emit(json)
}

/// `--split` names the divider, the same word `mv` and `insert-pane` use.
/// Horizontal stacks the new pane below; vertical places it to the right.
pub(crate) fn split_dir(split: SpawnSplit) -> SplitDir {
    Direction::from(split).wire()
}

/// Print the freshly spawned Terminal id — human line (the bare id when
/// piped, [`crate::output::created`]) or the stable JSON document ([`phux_client::spawn::spawned_document`], the builder the MCP
/// `phux_spawn` tool also returns).
fn print_spawned(terminal_id: &ResourceId, replayed: bool, json: bool) -> ExitCode {
    if json {
        return crate::output::json(&spawned(terminal_id, replayed));
    }
    let selector = far::address(terminal_id);
    let verb = if replayed {
        "Found pane (an earlier spawn with this key)"
    } else {
        "Created pane"
    };
    created!(
        selector,
        "{verb} {selector}. Next: `phux snapshot {selector}`."
    );
    ExitCode::SUCCESS
}

/// The JSON document, with the computer that was asked when it is another
/// one: the pane's number is that one's.
fn spawned(terminal_id: &ResourceId, replayed: bool) -> serde_json::Value {
    let mut payload = phux_client::spawn::spawned_document(terminal_id, replayed);
    if let Some(computer) = far::asked() {
        payload["computer"] = serde_json::json!(computer);
    }
    payload
}

/// Report an app pane with the documents its helper opened, waiting up to
/// [`APP_DOCUMENTS_WAIT`] for them; a pane that exits first failed to start.
fn print_app(socket_path: &Path, pane: &ResourceId, json: bool) -> ExitCode {
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let found = rt.block_on(phux_client::app::documents_under(
        socket_path,
        pane,
        phux_client::app::APP_DOCUMENTS,
        APP_DOCUMENTS_WAIT,
    ));
    let documents = match found {
        Ok(Some(documents)) => documents,
        Ok(None) => {
            return json_err::Refusal::new(
                codes::SPAWN_FAILED,
                "the app pane exited before it opened any document",
                "run `phux agent app run NAME` inside a pane to see why",
                1,
            )
            .emit(json);
        }
        Err(err) => return json_err::report_no_server(json, &err, socket_path, "spawn"),
    };
    if json {
        let mut payload = spawned(pane, false);
        payload["documents"] = serde_json::json!(documents);
        return crate::output::json(&payload);
    }
    let selector = far::address(pane);
    let ids: Vec<&str> = documents
        .iter()
        .map(|document| document.id.as_str())
        .collect();
    outln!(
        "Created app pane {selector}; documents: {}. Next: `phux agent tree snapshot ID`.",
        if ids.is_empty() {
            "none yet".to_owned()
        } else {
            ids.join(" ")
        }
    );
    ExitCode::SUCCESS
}

/// Report a spawn reply after the caller handles its success and replay cases.
pub(super) fn report_spawn_failure(json: bool, reply: &SpawnResult) -> ExitCode {
    if let SpawnResult::Err(err) = reply {
        return report_spawn_error(json, err);
    }
    // Any other reply is outside the vocabulary this command understands.
    error!(
        "{}",
        phux_client::explain::unexpected_reply("SPAWN_RESOURCE")
    );
    ExitCode::FAILURE
}

/// Map the typed `SpawnError` to an actionable diagnostic
/// ([`phux_client::spawn::spawn_error_message`]), as the JSON error document
/// under `json`. Exits 1.
pub(crate) fn report_spawn_error(json: bool, err: &SpawnError) -> ExitCode {
    if phux_client::spawn::spawn_outcome_unknown(err) {
        return json_err::Refusal::new(
            codes::SPAWN_OUTCOME_UNKNOWN,
            phux_client::spawn::spawn_error_message(err),
            "run `phux ls` to see whether the pane exists before retrying",
            1,
        )
        .emit(json);
    }
    json_err::Refusal::new(
        codes::SPAWN_FAILED,
        phux_client::spawn::spawn_error_message(err),
        "check the command and working directory; `phux logs` has the server's view",
        1,
    )
    .emit(json)
}

/// Run `phux spawn` as parsed: refuse an `--app` the pane cannot host,
/// resolve `--idempotency-key`, then spawn.
pub(crate) fn run(args: crate::commands::SpawnArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::SpawnArgs {
        satellite,
        target,
        session,
        split,
        ratio,
        cwd,
        retain,
        idempotency_key,
        parent,
        app,
        browser,
        headless,
        display,
        json,
        command,
    } = args;
    // Another computer runs its own phux, which every server puts on its
    // panes' PATH; this binary's path means nothing there.
    let elsewhere = satellite.is_some() || far::asked().is_some();
    let program = || {
        if elsewhere {
            return "phux".to_owned();
        }
        std::env::current_exe().map_or_else(|_| "phux".to_owned(), |exe| exe.display().to_string())
    };
    let command = if display {
        phux_client::app::display_argv(&program(), &command)
    } else {
        command
    };
    let spec = app.as_deref().map(|name| phux_client::app::AppSpec {
        name,
        browser: browser.as_deref(),
        headless,
    });
    // Whether a pane can capture the app is the host's to say: only this one is known here.
    let local = spec.as_ref().filter(|_| !elsewhere);
    if let Some(refusal) = local.and_then(phux_client::app::pane_refusal) {
        return json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            refusal,
            "pass `--browser` for a browser, which a pane can mirror",
            crate::exit_codes::EXIT_USAGE,
        )
        .emit(json.json);
    }
    let app = spec.map(|spec| phux_client::app::helper_argv(&program(), spec));
    if app.is_some() && !command.is_empty() {
        return json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            "`--app` runs its own command; drop the command after `--`",
            "pass app arguments with `phux spawn -- phux agent app run NAME -- ARGS`",
            crate::exit_codes::EXIT_USAGE,
        )
        .emit(json.json);
    }
    // A satellite's panes are not this server's.
    let own = if parent.is_some() || satellite.is_some() || session.is_some() {
        None
    } else {
        let socket = socket.clone().unwrap_or_else(default_socket_path);
        crate::environment::own_terminal_id_on(&socket)
    };
    let parent = match parse_parent(parent.as_deref(), own) {
        Ok(parent) => parent,
        Err(message) => {
            return json_err::Refusal::new(
                json_err::codes::USAGE_ERROR,
                message,
                "name the parent as `@N` from `phux ls --json`",
                EXIT_USAGE,
            )
            .emit(json.json);
        }
    };
    match parse_key_arg(idempotency_key.as_deref(), json.json) {
        Ok(idempotency_key) => run_spawn(
            satellite,
            target,
            session,
            split,
            ratio,
            cwd,
            json.json,
            socket,
            SpawnCommand {
                app: app.is_some(),
                argv: app.unwrap_or(command),
            },
            SpawnDurability {
                retain_secs: retain
                    .map(|retain| u32::try_from(retain.secs_ceil()).unwrap_or(u32::MAX)),
                idempotency_key,
            },
            parent,
        ),
        Err(code) => code,
    }
}

#[cfg(test)]
mod tests;

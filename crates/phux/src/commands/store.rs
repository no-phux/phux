//! The work store of this computer, which keeps mail and claims: its client,
//! the background process that alone writes it, and what a failure says.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::recovery::Recovery;
use phux_work::{Client, Endpoint, KeeperExit, Launcher};

use super::json_err::codes;

/// A keeper with no request for this long exits; the next verb starts another.
const KEEPER_IDLE_EXIT: Duration = Duration::from_secs(600);
/// Overrides [`KEEPER_IDLE_EXIT`] for a keeper started without `--idle-exit`.
const KEEPER_IDLE_ENV: &str = "PHUX_WORK_IDLE_EXIT_SECS";

fn endpoint() -> Endpoint {
    Endpoint::new(
        &phux_config::instance::state_dir(),
        &phux_config::instance::runtime_dir(),
    )
}

/// The client of the store, which starts a keeper when none answers.
pub(crate) fn client() -> Result<Client, phux_work::Error> {
    let endpoint = endpoint();
    let program = phux_config::instance::running_executable().map_err(|err| {
        phux_work::Error::Keeper(format!("could not find this phux binary: {err}"))
    })?;
    let log = endpoint.store.parent().map(|dir| dir.join("keeper.log"));
    let args = vec!["keeper".into()];
    let launcher = Launcher { program, args, log };
    Ok(Client::new(endpoint, Some(launcher)))
}

/// The machines whose mail is in this store: those with a satellite credential
/// that still opens it, as the hub's listener asks for.
fn joined() -> Result<Vec<String>, String> {
    let path = phux_server::workload::WorkloadPaths::from_env().registry;
    let registry = phux_server::workload::WorkloadRegistry::load(&path)
        .map_err(|why| format!("could not read which machines joined: {why}"))?;
    let now = jiff::Timestamp::now().as_second();
    let live = registry.credentials().iter();
    Ok(live
        .filter(|credential| credential.is_active_at(now))
        .filter_map(|credential| credential.satellite().map(str::to_owned))
        .collect())
}

pub(crate) fn keeper(idle_exit: Option<u64>) -> ExitCode {
    let idle = idle_exit
        .or_else(|| std::env::var(KEEPER_IDLE_ENV).ok()?.parse().ok())
        .map_or(KEEPER_IDLE_EXIT, Duration::from_secs);
    match phux_work::run_keeper(&endpoint(), idle, &joined) {
        Ok(KeeperExit::StoreFailed) => ExitCode::from(1),
        Ok(
            KeeperExit::Idle | KeeperExit::AlreadyRunning | KeeperExit::Stale | KeeperExit::Gone,
        ) => ExitCode::SUCCESS,
        Err(err) => {
            error!("{err}");
            ExitCode::from(1)
        }
    }
}

/// Say what is wrong with the store, in a document with `schema` or in words.
pub(crate) fn report(json: bool, err: &phux_work::Error, schema: &str) -> ExitCode {
    report_with_recovery(json, err, schema, None)
}

pub(crate) fn report_with_recovery(
    json: bool,
    err: &phux_work::Error,
    schema: &str,
    recovery: Option<&Recovery>,
) -> ExitCode {
    let (code, exit, remedy) = classify(err);
    let remedy = if code == codes::USAGE_ERROR {
        "run `phux mail --help` or `phux claim --help` for usage"
    } else {
        remedy
    };
    if json {
        emit_json_error_as(schema, code, &err.to_string(), remedy, exit, recovery)
    } else {
        error!("{}", err);
        if let Some(recovery) = recovery
            && err.write_outcome_unknown()
            && let Some(id) = &recovery.operation_id
        {
            hint!("work-store operation id: {id}; keep it for reconciliation");
        }
        hint!("{remedy}");
        ExitCode::from(exit)
    }
}

const fn classify(err: &phux_work::Error) -> (&'static str, u8, &'static str) {
    match err {
        phux_work::Error::OperationConflict { .. } => (
            codes::MISSION_OPERATION_CONFLICT,
            1,
            "inspect the original operation; use a new id only for a deliberately different write",
        ),
        phux_work::Error::UnsupportedSchema { .. } => (
            codes::MISSION_UNSUPPORTED_SCHEMA,
            1,
            "a newer phux wrote this store; `phux update` gets the newest",
        ),
        phux_work::Error::Busy => (
            codes::MISSION_BUSY,
            1,
            "retry; if it persists, check `keeper.log` beside the work store",
        ),
        phux_work::Error::OtherBuild { .. } => (
            codes::MISSION_BUSY,
            1,
            "restart the programs that still run the older phux, then retry; repeating this is safe",
        ),
        phux_work::Error::Keeper(_) => (
            codes::MISSION_STORE,
            1,
            "the write may have committed; reconcile state before retrying. For keyed writes, keep the original operation id and identical arguments; never blindly use a fresh id. Check keeper.log beside the work store",
        ),
        phux_work::Error::NotAsked(_) | phux_work::Error::HubLost(_) => (
            codes::MISSION_STORE,
            1,
            "see that the hub runs, and with `phux workload list` there that it still knows this \
             computer. An older phux 2.0 on the hub refuses mail and claims until it is updated",
        ),
        phux_work::Error::NoClaim { .. } => (
            codes::CLAIM_NOT_FOUND,
            1,
            "inspect `phux claim list`; acquire anew rather than renewing an expired receipt. \
             If another address took it, such as the pane this agent has left, add `--as @N`",
        ),
        phux_work::Error::NoMail { .. } => (
            codes::MAIL_NOT_FOUND,
            1,
            "check the id with `phux mail read --all`",
        ),
        phux_work::Error::NotJoined { .. } => (
            codes::MAIL_NOT_JOINED,
            1,
            "on the hub run `phux host ticket --mail-only NAME`, then on that machine \
             `phux host join --mail-only -` with the code it prints",
        ),
        phux_work::Error::InvalidOperationId(_) | phux_work::Error::InvalidText { .. } => (
            codes::USAGE_ERROR,
            2,
            "run `phux mail --help` or `phux claim --help` for usage",
        ),
        _ => (
            codes::MISSION_STORE,
            1,
            "check permissions on the work store",
        ),
    }
}

fn emit_json_error_as(
    schema: &str,
    code: &str,
    message: &str,
    remedy: &str,
    exit: u8,
    recovery: Option<&Recovery>,
) -> ExitCode {
    let mut doc = serde_json::json!({
        "schema": schema,
        "schema_version": super::coord::SCHEMA_VERSION,
        "error": {"code": code, "message": message},
        "remedy": remedy,
        "exit_code": exit,
    });
    if let Some(recovery) = recovery {
        doc["error"]["recovery"] = serde_json::json!(recovery);
    }
    match serde_json::to_string(&doc) {
        Ok(line) => eprintln!("{line}"),
        Err(err) => eprintln!("error: {message} ({err})"),
    }
    ExitCode::from(exit)
}

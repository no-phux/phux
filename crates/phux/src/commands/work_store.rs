//! The local store of mail and claims: who may write it, and what it
//! refuses.
//!
//! One background process, the keeper, has the store open. Every verb asks
//! it, and starts it when none answers.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::recovery::Recovery;
use phux_work::{Client, Endpoint, Error, KeeperExit, Launcher};

use super::json_err::codes;

/// A keeper with no request for this long exits; the next verb starts another.
const IDLE_EXIT: Duration = Duration::from_mins(10);
/// Overrides [`IDLE_EXIT`] for a keeper started without `--idle-exit`.
const IDLE_ENV: &str = "PHUX_WORK_IDLE_EXIT_SECS";

fn endpoint() -> Endpoint {
    Endpoint::new(
        &phux_config::instance::state_dir(),
        &phux_config::instance::runtime_dir(),
    )
}

pub(crate) fn client(json: bool, schema: &str) -> Result<Client, ExitCode> {
    let endpoint = endpoint();
    let program = phux_config::instance::running_executable().map_err(|why| {
        let why = Error::Keeper(format!("could not find this phux binary: {why}"));
        report(json, &why, schema)
    })?;
    let log = endpoint.store.parent().map(|dir| dir.join("keeper.log"));
    let args = vec!["mail".into(), "keeper".into()];
    Ok(Client::new(endpoint, Some(Launcher { program, args, log })))
}

/// Be the keeper, until nobody has asked for anything for a while.
pub(crate) fn keep(idle_exit: Option<u64>) -> ExitCode {
    let idle = idle_exit.or_else(|| std::env::var(IDLE_ENV).ok()?.parse().ok());
    let idle = idle.map_or(IDLE_EXIT, Duration::from_secs);
    match phux_work::run_keeper(&endpoint(), idle) {
        Ok(KeeperExit::StoreFailed) => ExitCode::from(1),
        Ok(KeeperExit::Idle | KeeperExit::AlreadyRunning | KeeperExit::Stale) => ExitCode::SUCCESS,
        Err(why) => {
            error!("{why}");
            ExitCode::from(1)
        }
    }
}

/// Say what the store refused. `schema` names the verb's documents.
pub(crate) fn report(json: bool, why: &Error, schema: &str) -> ExitCode {
    report_with_recovery(json, why, schema, None)
}

pub(crate) fn report_with_recovery(
    json: bool,
    why: &Error,
    schema: &str,
    recovery: Option<&Recovery>,
) -> ExitCode {
    let (code, exit, remedy) = classify(why);
    if json {
        return report_json(schema, (code, exit, remedy), why, recovery);
    }
    error!("{why}");
    if let Some(id) = recovery.and_then(|recovery| recovery.operation_id.as_ref()) {
        hint!("work-store operation id: {id}; keep it for reconciliation");
    }
    hint!("{remedy}");
    ExitCode::from(exit)
}

fn report_json(
    schema: &str,
    (code, exit, remedy): (&str, u8, &str),
    why: &Error,
    recovery: Option<&Recovery>,
) -> ExitCode {
    let mut document = serde_json::json!({
        "schema": schema,
        "schema_version": 1,
        "error": {"code": code, "message": why.to_string()},
        "remedy": remedy,
        "exit_code": exit,
    });
    if let Some(recovery) = recovery {
        document["error"]["recovery"] = serde_json::json!(recovery);
    }
    eprintln!("{document}");
    ExitCode::from(exit)
}

const fn classify(why: &Error) -> (&'static str, u8, &'static str) {
    match why {
        Error::OperationConflict { .. } => (
            codes::MISSION_OPERATION_CONFLICT,
            1,
            "inspect the original operation; use a new id only for a deliberately different write",
        ),
        Error::UnsupportedSchema { .. } => (
            codes::MISSION_UNSUPPORTED_SCHEMA,
            1,
            "a newer phux wrote this store; `phux update` gets the newest",
        ),
        Error::Busy => (
            codes::MISSION_BUSY,
            1,
            "retry; if it persists, check `keeper.log` beside the work store",
        ),
        Error::OtherBuild { .. } => (
            codes::MISSION_BUSY,
            1,
            "restart the programs that still run the older phux, then retry; repeating this is safe",
        ),
        Error::Keeper(_) => (
            codes::MISSION_STORE,
            1,
            "the write may have committed; reconcile state before retrying. For keyed writes, keep the original operation id and identical arguments; never blindly use a fresh id. Check keeper.log beside the work store",
        ),
        Error::NoClaim { .. } => (
            codes::CLAIM_NOT_FOUND,
            1,
            "inspect `phux claim list`; acquire anew rather than renewing an expired receipt. \
             If another address took it, such as the pane this agent has left, add `--as @N`",
        ),
        Error::NoMail { .. } => (
            codes::MAIL_NOT_FOUND,
            1,
            "check the id with `phux mail read --all`",
        ),
        Error::InvalidOperationId(_) | Error::InvalidText { .. } => (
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

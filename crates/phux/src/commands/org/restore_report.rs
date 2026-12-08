//! How `phux restore` prints what it would relaunch, and what it did.

use std::collections::BTreeMap;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_client::org::{KeyNames, OrgError};
use phux_protocol::ids::ResourceKey;
use phux_protocol::wire::frame::{Committed, RESTORE_PLAN_KEY, Scope};

use super::SCHEMA_VERSION;
use super::raw_relaunch;

/// The server's [`RESTORE_PLAN_KEY`] answer: what a relaunch of each pane
/// would do, by resource key, from the admission the relaunch itself runs.
/// Empty from a server that predates the key.
pub(super) async fn fetch_plan(conn: &mut Connection) -> BTreeMap<String, String> {
    let Ok(reply) = conn
        .request_metadata(0x7578, Scope::Global, RESTORE_PLAN_KEY.to_owned())
        .await
    else {
        return BTreeMap::new();
    };
    let (answer, _) = reply.into_parts();
    let Ok(Some(bytes)) = answer else {
        return BTreeMap::new();
    };
    parse_plan(&bytes)
}

pub(super) fn parse_plan(bytes: &[u8]) -> BTreeMap<String, String> {
    let Ok(plan) = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(bytes)
    else {
        return BTreeMap::new();
    };
    plan.into_iter()
        .filter_map(|(key, entry)| {
            let text = |name: &str| entry.get(name).and_then(serde_json::Value::as_str);
            let line = match (text("action"), text("refused")) {
                (Some(action), _) => action.to_owned(),
                (None, Some(reason)) => format!("{REFUSED}{reason}"),
                (None, None) => return None,
            };
            Some((key, line))
        })
        .collect()
}

const REFUSED: &str = "refused: ";

/// `phux restore --dry-run`: what each pane's relaunch would do, as the
/// server's plan says; from a server without one, its resume command or a
/// shell.
pub(super) fn render_dry_run(
    names: &KeyNames,
    targets: &[ResourceKey],
    plan: &BTreeMap<String, String>,
    resumes: &BTreeMap<String, super::super::program_resume::ResumeLine>,
    json: bool,
) -> ExitCode {
    let rows: Vec<(String, String)> = targets
        .iter()
        .map(|key| {
            let name = names.display(*key.as_bytes());
            let key = key.to_string();
            let action = plan.get(&key).cloned().unwrap_or_else(|| {
                resumes.get(&key).map_or_else(
                    || "shell".to_owned(),
                    super::super::program_resume::ResumeLine::display,
                )
            });
            (name, action)
        })
        .collect();
    if json {
        let entries: Vec<serde_json::Value> = rows
            .iter()
            .map(|(key, action)| serde_json::json!({ "key": key, "action": action }))
            .collect();
        return crate::output::json(&serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "dry_run": true,
            "restored": entries,
        }));
    }
    if rows.is_empty() {
        outln!("Nothing to restore: no pane was ended by a server restart.");
        return ExitCode::SUCCESS;
    }
    let panes = if rows.len() == 1 { "pane" } else { "panes" };
    let admitted = rows
        .iter()
        .filter(|(_, action)| !action.starts_with(REFUSED))
        .count();
    if admitted == rows.len() {
        outln!("would relaunch {admitted} {panes}");
    } else {
        outln!("would relaunch {admitted} of {} {panes}", rows.len());
    }
    for (key, action) in &rows {
        outln!("  {key}  {action}");
    }
    ExitCode::SUCCESS
}

/// The `phux restore --json` document: one entry per resource.
pub(super) fn restore_document(
    names: &KeyNames,
    results: &[(ResourceKey, Result<Committed, OrgError>)],
) -> ExitCode {
    let entries: Vec<serde_json::Value> = results
        .iter()
        .map(|(key, result)| match result {
            Ok(committed) => serde_json::json!({
                "key": names.display(*key.as_bytes()),
                "result": "relaunched",
                "terminal_id": committed
                    .target
                    .as_ref()
                    .map(|live| phux_client::selector::format_terminal_id(&live.resource)),
            }),
            Err(err) => serde_json::json!({
                "key": names.display(*key.as_bytes()),
                "result": "refused",
                "code": err.code(),
                "message": err.to_string(),
                "review": raw_relaunch::needs_review(err)
                    .then(|| raw_relaunch::review_command(&names.display(*key.as_bytes()))),
            }),
        })
        .collect();
    let code = crate::output::json(&serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "restored": entries,
    }));
    if results.iter().any(|(_, result)| result.is_err()) {
        ExitCode::from(2)
    } else {
        code
    }
}

/// The human `phux restore` report ([`restore_lines`]).
pub(super) fn render_restore(
    names: &KeyNames,
    results: &[(ResourceKey, Result<Committed, OrgError>)],
    session: Option<&str>,
    verbose: bool,
) -> ExitCode {
    if results.is_empty() {
        outln!("Nothing to restore: no pane was ended by a server restart.");
        return ExitCode::SUCCESS;
    }
    for line in restore_lines(names, results, session, verbose) {
        outln!("{line}");
    }
    if results.iter().any(|(_, result)| result.is_err()) {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

/// `relaunched 12 panes` (`in SESSION`), then `^abc123  refused: ...` for
/// each refusal; `verbose` adds a line for every relaunch.
pub(super) fn restore_lines(
    names: &KeyNames,
    results: &[(ResourceKey, Result<Committed, OrgError>)],
    session: Option<&str>,
    verbose: bool,
) -> Vec<String> {
    let total = results.len();
    let relaunched = results.iter().filter(|(_, result)| result.is_ok()).count();
    let panes = if total == 1 { "pane" } else { "panes" };
    let scope = session.map_or_default(|name| format!(" in {name}"));
    let mut lines = vec![if relaunched == total {
        format!("relaunched {total} {panes}{scope}")
    } else {
        format!("relaunched {relaunched} of {total} {panes}{scope}")
    }];
    for (key, result) in results {
        let key = names.display(*key.as_bytes());
        match result {
            Ok(committed) if verbose => lines.push(committed.target.as_ref().map_or_else(
                || format!("  {key}  relaunched"),
                |live| {
                    format!(
                        "  {key}  relaunched as {}",
                        phux_client::selector::format_terminal_id(&live.resource)
                    )
                },
            )),
            Ok(_) => {}
            Err(err) => lines.extend(raw_relaunch::refused_lines(&key, err)),
        }
    }
    lines
}

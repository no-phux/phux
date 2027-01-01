//! `phux doctor --remote HOST`: another machine's "What works here", asked of
//! its server (`HOST_CHECKLIST`, the list a phone reads). Each fix is shown as
//! one command to run from here: `phux new --remote` runs it there in a pane
//! that stays open on a shell, so its output can be read.

use std::process::ExitCode;

use super::checklist;
use crate::commands::json_err::Refusal;
use crate::commands::host::fix_from_here;

/// Exit 0 when the list came back (an item that is off is not a failure, as
/// locally), 1 when it could not be had.
pub(crate) fn run(json: bool, host: &str) -> ExitCode {
    match crate::commands::verbs::checklist_of(host, CHECKS_TAKE) {
        Ok(doc) => show(json, host, &doc),
        Err(refusal) => refusal.emit(json),
    }
}

fn show(json: bool, host: &str, doc: &serde_json::Value) -> ExitCode {
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "host": host,
            "checklist": doc,
        }));
    }
    let color = crate::output::color_enabled(std::io::IsTerminal::is_terminal(&std::io::stdout()));
    let heading = format!("What works on {host}");
    out!(
        "{}",
        super::render::text(checklist::render_doc(doc, &heading, color, &|command| {
            fix_from_here(host, command)
        }))
    );
    ExitCode::SUCCESS
}

/// For `host add`: what works on the new host. Bounded.
pub(crate) fn checklist_for_add(host: &str) -> Result<serde_json::Value, Refusal> {
    crate::commands::verbs::checklist_of(host, ASK_TIMEOUT)
}

/// How long all the checks there may take: its server gives them 30 s.
const CHECKS_TAKE: std::time::Duration = std::time::Duration::from_secs(35);

/// How long `host add` waits for the new host's checklist.
const ASK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

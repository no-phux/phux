//! `phux doctor --remote HOST`: another machine's "What works here", asked of
//! its server (`HOST_CHECKLIST`, the list a phone reads). Each fix is shown as
//! one command to run from here: `phux new --remote` runs it there in a pane
//! that stays open on a shell, so its output can be read.

use std::process::ExitCode;

use super::checklist;
use crate::commands::json_err::Refusal;
use crate::commands::sh_quote;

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

/// `command`, a fix meant for `host`'s own shell, as one command run here.
pub(crate) fn fix_from_here(host: &str, command: &str) -> String {
    let script = format!("{command}; exec \"${{SHELL:-sh}}\" -l");
    format!(
        "phux new --remote {} -- sh -lc {}",
        sh_quote(host),
        sh_quote(&script)
    )
}

/// For `host add`: what works on the new host. Bounded.
pub(crate) fn checklist_for_add(host: &str) -> Result<serde_json::Value, Refusal> {
    crate::commands::verbs::checklist_of(host, ASK_TIMEOUT)
}

/// What `host`'s checklist `doc` says about its agent integrations when some
/// are missing, then each fix as a command run from here. `None` when they are
/// fine, or nothing that is run there helps.
pub(crate) fn agent_lines(host: &str, doc: &serde_json::Value) -> Option<Vec<String>> {
    let row = doc["items"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == "agent_status" && row["status"] == "off")?;
    let fixes = row["fix_command"].as_str().filter(|fix| !fix.is_empty())?;
    let mut lines = vec![format!(
        "On {host}: {}. Set it up from here:",
        row["reason"].as_str()?
    )];
    for command in fixes.lines() {
        lines.push(format!("  {}", fix_from_here(host, command)));
    }
    Some(lines)
}

/// How long all the checks there may take: its server gives them 30 s.
const CHECKS_TAKE: std::time::Duration = std::time::Duration::from_secs(35);

/// How long `host add` waits for the new host's checklist.
const ASK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::{agent_lines, fix_from_here};

    /// Only an agent item that is off speaks, with one runnable line per fix.
    #[test]
    fn host_add_names_missing_integrations_with_their_fixes() {
        let doc = |status: &str| {
            serde_json::json!({"items": [
                {"id": "skill", "status": "off", "reason": "x", "fix_command": "y"},
                {"id": "agent_status", "status": status,
                 "reason": "no agent integration for pi", "fix_command": "pi install npm:@phux/pi"},
            ]})
        };
        assert_eq!(agent_lines("mini", &doc("ok")), None);
        let lines = agent_lines("mini", &doc("off")).expect("off speaks");
        assert_eq!(
            lines[0],
            "On mini: no agent integration for pi. Set it up from here:"
        );
        assert_eq!(
            lines[1],
            format!("  {}", fix_from_here("mini", "pi install npm:@phux/pi"))
        );
        assert_eq!(lines.len(), 2);
    }

    /// Without one there is nothing to set up from here.
    #[test]
    fn nothing_is_said_where_no_command_helps() {
        for fix in [serde_json::Value::Null, "".into()] {
            let doc = serde_json::json!({"items": [
                {"id": "agent_status", "status": "off", "reason": "x", "fix_command": fix},
            ]});
            assert_eq!(agent_lines("mini", &doc), None);
        }
    }

    /// The install line runs unchanged in a POSIX shell on the host, and the
    /// pane stays on a shell afterwards so its output can be read.
    #[test]
    fn a_fix_runs_there_from_here_and_leaves_a_shell() {
        assert_eq!(
            fix_from_here("mini", "pi install npm:@phux/pi"),
            concat!(
                "phux new --remote 'mini' -- sh -lc ",
                "'pi install npm:@phux/pi; exec \"$",
                "{SHELL:-sh}\" -l'"
            )
        );
        let quoted = fix_from_here("me@box", "echo 'hi' && true");
        assert!(quoted.contains(r"echo '\''hi'\'' && true"), "{quoted}");
    }
}

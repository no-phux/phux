//! `phux ls -q`: names only, one per line, for `for s in $(phux ls -q)`.
//!
//! Bare: every session name, sorted. With SESSION: that session's pane ids
//! (`@N`). With `--all`: `HOST<TAB>SESSION` for every reachable machine.
//! Never collapsed, never decorated.

use std::process::ExitCode;

use phux_client::selector::format_terminal_id;
use phux_client::{org::OrgInventory, resource};
use phux_core::host_list::HostListJson;
use phux_protocol::wire::info::SessionSnapshot;

use crate::commands::json_err::{self, codes};

/// The lines `phux ls -q [SESSION]` prints, or the refusal for a session
/// that does not exist.
pub(super) fn quiet_lines(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    session: Option<&str>,
) -> Result<Vec<String>, ExitCode> {
    let Some(name) = session else {
        let mut names: Vec<String> = snapshot.sessions.iter().map(|s| s.name.clone()).collect();
        names.sort();
        names.dedup();
        return Ok(names);
    };
    let Some(session) = snapshot.sessions.iter().find(|s| s.name == name) else {
        return Err(json_err::Refusal::new(
            codes::NO_SUCH_TARGET,
            format!("no such session: {name}"),
            "run `phux ls -q` to see sessions",
            crate::exit_codes::EXIT_FAILURE,
        )
        .emit(false));
    };
    let finished = organization
        .and_then(|inventory| {
            inventory
                .session_by_live(session.id)
                .map(|record| (inventory, record))
        })
        .into_iter()
        .flat_map(|(inventory, record)| inventory.members(&record.key))
        .filter(|record| record.kind.is_terminal())
        .filter_map(|record| record.finished.as_ref());
    Ok(resource::terminals_in(snapshot, session.id)
        .map(|pane| &pane.id)
        .chain(finished)
        .map(format_terminal_id)
        .collect())
}

/// `phux ls --all -q`: `HOST<TAB>SESSION` for every session of every
/// machine that answered, in host order then name order.
pub(super) fn quiet_host_lines(doc: &HostListJson) -> Vec<String> {
    doc.hosts
        .iter()
        .filter(|host| host.reachable)
        .flat_map(|host| {
            host.sessions
                .iter()
                .map(move |session| format!("{}\t{}", host.name, session.name))
        })
        .collect()
}

/// Print `lines`, one per line.
pub(super) fn print(lines: &[String]) -> ExitCode {
    for line in lines {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

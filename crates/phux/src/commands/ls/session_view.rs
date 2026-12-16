//! `phux ls SESSION`: one session's summary, then its panes, exceptions
//! first.

use std::process::ExitCode;

use phux_client::glance::{self, MemberGlance, Sources};
use phux_client::org::KeyNames;

use phux_protocol::wire::info::SessionInfo;

use crate::commands::json_err::{self, codes};
use crate::human::{Table, key_values, name_cell};

use super::glance_rows::glance_status;
use super::lines::{lifetime_label, panes_summary};

/// `phux ls SESSION`: the session's glance fields (its `-l` fields with
/// `detail`), then one row per pane, exceptions first.
pub(super) fn print_one_session(sources: Sources<'_>, name: &str, detail: bool) -> ExitCode {
    let Some(session) = sources.snapshot.sessions.iter().find(|s| s.name == name) else {
        return no_such_session(name, false);
    };
    for line in one_session_lines(sources, session, detail) {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

pub(super) fn no_such_session(name: &str, json: bool) -> ExitCode {
    json_err::Refusal::new(
        codes::NO_SUCH_TARGET,
        format!("no such session: {name}"),
        "run `phux ls` to see sessions",
        crate::exit_codes::EXIT_FAILURE,
    )
    .emit(json)
}

pub(super) fn one_session_lines(
    sources: Sources<'_>,
    session: &SessionInfo,
    detail: bool,
) -> Vec<String> {
    let mut names = None;
    let mut fields = vec![("Session", name_cell(&session.name))];
    let members = if detail {
        names = sources.organization.map(KeyNames::of_inventory);
        let row = phux_client::session_list::session_json(
            sources.snapshot,
            sources.organization,
            session,
        );
        let key = sources
            .organization
            .and_then(|inventory| inventory.session_by_live(session.id))
            .zip(names.as_ref())
            .map(|(record, names)| names.display(*record.key.as_bytes()));
        fields.push(("Panes", panes_summary(&row)));
        fields.push(("Tabs", row.windows.to_string()));
        let lifetime = lifetime_label(row.lifetime);
        if !lifetime.is_empty() {
            fields.push(("Lifetime", lifetime.to_owned()));
        }
        fields.push(("Clients", row.attached_clients.to_string()));
        if let Some(key) = key {
            fields.push(("Key", key));
        }
        glance::members(sources, session)
    } else {
        let (glance, members) = glance::session_with_members(sources, session);
        fields.push(("Status", glance_status(&glance)));
        fields.push(("Clients", glance.attached_clients.to_string()));
        members
    };
    let mut lines = key_values(&fields);
    lines.push(String::new());
    if members.is_empty() {
        lines.push("(no panes)".to_owned());
        return lines;
    }
    let mut table = if detail {
        Table::new(&["PANE", "KEY", "STATE", "AGENT", "TITLE", "DIRECTORY", "RUN"])
    } else {
        Table::new(&["PANE", "STATE", "AGENT", "TITLE", "DIRECTORY"])
    };
    for member in &members {
        table.row(member_cells(member, detail, names.as_ref()));
    }
    lines.extend(table.lines());
    lines
}

/// One pane's cells: selector, state, agent, title, directory; with
/// `detail` also its key and its revision and run.
pub(super) fn member_cells(
    member: &MemberGlance,
    detail: bool,
    names: Option<&KeyNames>,
) -> Vec<String> {
    let mut cells = vec![member.selector()];
    if detail {
        let key = member.key.zip(names);
        cells.push(key.map_or_else(String::new, |(key, names)| names.display(*key.as_bytes())));
    }
    cells.push(member.status.clone());
    cells.push(member.agent.as_deref().map_or_default(printable));
    cells.push(member.title.as_deref().map_or_default(printable));
    cells.push(member.cwd.as_deref().map_or_default(home_relative));
    if detail {
        cells.push(member.record.clone().unwrap_or_default());
    }
    cells
}

/// Program-set text without control or bidi characters, so it cannot
/// rewrite the listing around it.
pub(super) fn printable(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() && !phux_tui::render::is_bidi_control(*ch))
        .collect()
}

/// `dir` with the home directory spelled `~`.
pub(super) fn home_relative(dir: &str) -> String {
    let dir = printable(dir);
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return dir;
    }
    if dir == home {
        return "~".to_owned();
    }
    match dir.strip_prefix(&home) {
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => dir,
    }
}

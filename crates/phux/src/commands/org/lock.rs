//! `phux lock TAB` / `phux unlock TAB`: lock a tab against close.

use std::process::ExitCode;

use phux_client::layout_ops::LayoutOps;
use phux_client::org;
use phux_client::selector::{self, GroupRef, Selector};

use super::{finish, records, run_on_server};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::server_target::ServerSpec;

/// Lock (`locked`) or unlock the tab `target` names (`SESSION:N` or
/// `SESSION:NAME`). A locked tab refuses every close, from any client,
/// until it is unlocked; killing its whole session still ends it.
pub(crate) fn run_lock(target: &str, locked: bool, json: bool, server: ServerSpec) -> ExitCode {
    let verb = if locked { "lock" } else { "unlock" };
    let Ok(Selector::Group(session, group)) = selector::parse(target) else {
        return Refusal::new(
            codes::INVALID_SELECTOR,
            format!("{verb}: '{target}' names no tab"),
            "name a tab as SESSION:N or SESSION:NAME (`phux help targets`)",
            2,
        )
        .emit(json);
    };
    let missing = || {
        Refusal::new(
            codes::NO_SUCH_TARGET,
            format!("{verb}: no tab {target}"),
            "run `phux ls` to see sessions and their tabs",
            crate::exit_codes::EXIT_FAILURE,
        )
    };
    run_on_server(server, verb, json, async |conn| {
        let inventory = records(conn, verb).await?;
        let live = inventory.session_named(&session).and_then(|s| s.live);
        let arrangement = LayoutOps::new(conn, live.ok_or_else(missing)?, 0x5100)
            .read_arrangement()
            .await;
        let read = arrangement.map_err(|_| missing())?;
        let groups = &read.document.groups;
        let found = match &group {
            GroupRef::Index(n) => groups.get(usize::from(*n)),
            GroupRef::Tag(name) => groups.iter().find(|g| g.name == *name),
        };
        let found = found.ok_or_else(missing)?;
        let result = org::lock_group(conn, read.key, found.id, locked).await;
        let summary = format!("{verb}ed {target}");
        finish(json, verb, target, target, result, &summary)
    })
}

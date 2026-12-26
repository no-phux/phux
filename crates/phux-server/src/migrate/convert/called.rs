//! Names of sessions that no target can say.

use std::collections::BTreeSet;

use phux_core::block::means_something_else;
use phux_core::session::MAX_NAME_BYTES;

use super::Work;

impl Work<'_> {
    /// 1.x took names that a command reads as something else: `a:1` is a tab of
    /// `a`. 2.0 takes no new one, so each comes along under one that it takes.
    pub(super) fn call_sessions(&mut self) {
        let sessions = &mut self.rows.sessions;
        let mut taken: BTreeSet<_> = sessions.iter().map(|one| one.name.clone()).collect();
        for session in sessions {
            if means_something_else(&session.name) {
                session.name = free(&sayable(&session.name), &taken);
                taken.insert(session.name.clone());
            }
        }
    }
}

/// What is left of it without the signs.
fn sayable(name: &str) -> String {
    let mut name = name.replace(':', "-");
    while name.contains("/@") {
        name = name.replace("/@", "/");
    }
    let name = name.trim_start_matches(['@', '#', '%', '^']);
    if name.trim().is_empty() || [".", "="].contains(&name) {
        "unnamed".to_owned()
    } else {
        name.to_owned()
    }
}

/// `name`, or with the first number behind it that makes it nobody else's and
/// no word that means something else.
fn free(name: &str, taken: &BTreeSet<String>) -> String {
    let numbered = (2_u32..).map(|n| {
        let end = format!("-{n}");
        let room = name.floor_char_boundary(MAX_NAME_BYTES - end.len());
        name[..room].to_owned() + &end
    });
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|name| !taken.contains(name) && !means_something_else(name))
        .unwrap_or_else(|| unreachable!("there are more numbers than sessions"))
}

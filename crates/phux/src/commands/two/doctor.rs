//! What `phux doctor` says of a 2.0 server.

use std::path::Path;

use super::{Refusal, connect};
use crate::commands::doctor::Check;
use crate::commands::doctor::count;
use crate::commands::update::handoff::command_at;

/// Whether it answers, and what it has.
pub(crate) async fn doctor(socket: &Path) -> Check {
    let view = async {
        let mut link = connect(socket).await?;
        let host = link.host().await.map_err(Refusal::from)?;
        Ok::<_, Refusal>((link.version().to_owned(), host))
    };
    let (program, host) = match view.await {
        Ok(seen) => seen,
        Err(no) => {
            return Check::fail(
                "server",
                no.err.message,
                "`phux server restart` starts it anew",
            );
        }
    };
    let here = host.sessions.iter().filter(|line| line.host == host.host);
    // The intake is there before anyone made a session.
    let here = here.filter(|line| line.session.key != host.intake || line.blocks > 0);
    let blocks: usize = here.clone().map(|line| line.blocks as usize).sum();
    let detail = format!(
        "reachable at {} ({}, {}); {program}",
        socket.display(),
        count(here.count(), "session", "sessions"),
        count(blocks, "block", "blocks"),
    );
    let ours = env!("PHUX_VERSION_LABEL");
    if program == ours {
        return Check::pass("server", detail);
    }
    let upgrade = command_at(socket);
    let upgrade = format!("`{upgrade}` takes it along; what runs in it goes on");
    Check::warn("server", format!("{detail}; this phux is {ours}"), upgrade)
}

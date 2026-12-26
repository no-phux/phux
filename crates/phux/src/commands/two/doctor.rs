//! What `phux doctor` says of a 2.0 server.

use std::path::Path;
use std::time::Duration;

use phux_protocol::v2::host::CHECKLIST;
use serde_json::{Value, json};

use super::{EXIT_FAILURE, EXIT_UNREACHABLE, Refusal, codes, connect};
use crate::commands::attach::far::{Ends, Far, Takes};
use crate::commands::build_cli_runtime;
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

/// What works on `computer`, as its own server says.
pub(crate) fn checklist_of(computer: &str, within: Duration) -> Result<Value, Refusal> {
    let runtime = build_cli_runtime().map_err(|why| {
        let message = format!("no connection can be made: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    let far = Far::open(computer, Takes::Targets, Ends::OnEvery)?;
    let read = async {
        let mut link = connect(far.socket()).await?;
        Ok(link.read_host(CHECKLIST, &json!({})).await?)
    };
    let read = runtime.block_on(async { tokio::time::timeout(within, read).await });
    read.unwrap_or_else(|_| {
        let message = format!("'{computer}' did not say within {} s", within.as_secs());
        let remedy = "`phux host ls` says how each computer is";
        Err(Refusal::new(
            codes::TIMEOUT,
            message,
            remedy,
            EXIT_UNREACHABLE,
        ))
    })
}

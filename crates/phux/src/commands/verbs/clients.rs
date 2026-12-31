//! `phux clients`: who is connected, and what each one shows.

use std::process::ExitCode;

use phux_protocol::v2::ClientLine;
use serde_json::{Value, json};

use super::asks::at_of;
use super::{Done, Server};
use crate::human::{Table, name_cell};

/// What a client shows, in the words that people have for it.
pub(super) struct Viewing {
    /// The name of the session.
    pub(super) session: Option<String>,
    /// The key of the tab, as `phux ls --json` has it.
    pub(super) tab: Option<String>,
    /// `@N`, or `HOST/@N` on another computer.
    pub(super) pane: Option<String>,
}

/// One client in JSON, here and in `phux watch --clients`.
pub(super) fn client_json(line: &ClientLine, viewing: Option<&Viewing>) -> Value {
    let viewing =
        viewing.map(|at| json!({ "session": at.session, "tab": at.tab, "pane": at.pane }));
    json!({
        "client": line.client.id,
        "name": line.client.name,
        "platform": line.platform,
        "viewing": viewing,
    })
}

pub(super) async fn run(mut server: Server) -> Done {
    let host = server.host().await?;
    let own = server.link.client();
    let mut rows = Vec::new();
    for line in host.clients.iter().filter(|line| line.client.id != own) {
        let Some(key) = line.session else {
            rows.push((line, None));
            continue;
        };
        let pane = match line.block {
            Some(block) => server.called(&format!("^{}", block.block)).await?,
            None => Vec::new(),
        };
        let mut sessions = host.sessions.iter();
        let session = sessions.find(|one| one.session.key == key);
        let viewing = Viewing {
            session: session.map(|one| one.session.name.clone()),
            tab: line.tab.map(|tab| tab.to_string()),
            pane: pane.first().map(|pane| at_of(pane.alias.0)),
        };
        rows.push((line, Some(viewing)));
    }
    if server.json {
        let rows = rows.iter().map(|(line, at)| client_json(line, at.as_ref()));
        let clients: Vec<_> = rows.collect();
        return Ok(crate::output::json(
            &json!({ "schema_version": 1, "clients": clients }),
        ));
    }
    let mut table = Table::new(&["CLIENT", "NAME", "PLATFORM", "SESSION", "PANE"]);
    for (line, at) in rows {
        let at = at.as_ref();
        let session = at.and_then(|at| at.session.as_deref());
        table.row([
            line.client.id.to_string(),
            name_cell(&line.client.name),
            line.platform.as_deref().map_or_default(name_cell),
            session.map_or_default(name_cell),
            at.and_then(|at| at.pane.clone()).unwrap_or_default(),
        ]);
    }
    table.print();
    Ok(ExitCode::SUCCESS)
}

//! The kinds of blocks there are, as the creators that make them declare it.
//! Nothing here names a kind or a method.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use phux_client::blocks::same;
use phux_protocol::v2::Declaration;
use serde_json::{Value, json};

use crate::commands::verbs;

/// How long a server that may run has to say what others declared to it.
const SAYS_WITHIN: Duration = Duration::from_secs(2);

/// What the creators that come with phux declare, by name.
pub(crate) fn built_in() -> Vec<Declaration> {
    let own = phux_server::server::declarations();
    let beside = [
        phux_share::declaration(),
        phux_chat::declaration(),
        verbs::mission_declaration(),
    ];
    let mut all: Vec<_> = own.iter().chain(&beside).map(as_sent).collect();
    let programs = [
        phux_document::declaration(),
        phux_page::declaration(),
        phux_window::declaration(),
    ];
    all.extend(programs.iter().map(as_sent));
    all.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    all
}

/// As a server passes it on.
fn as_sent(declaration: &impl serde::Serialize) -> Declaration {
    same(declaration).unwrap_or_else(|why| unreachable!("a creator of phux's own: {why}"))
}

/// What others declared to the server on `socket`. `None`: none answers.
fn declared_to(socket: &Path) -> Option<Vec<Declaration>> {
    let runtime = crate::commands::cli_runtime().ok()?;
    let answer = runtime.block_on(async {
        let asked = verbs::declared_to(socket, SAYS_WITHIN);
        tokio::time::timeout(SAYS_WITHIN, asked).await
    });
    runtime.shutdown_background();
    answer.ok().flatten()
}

/// The kinds of this program and, when the server on `socket` answers, what
/// others declared to it.
pub(super) fn catalogue(socket: &Path) -> Value {
    let own = built_in();
    let there = declared_to(socket);
    let answered = there.is_some();
    let known: BTreeSet<_> = own.iter().map(|one| one.name.to_string()).collect();
    let others = there.into_iter().flatten();
    let others = others.filter(|one| !known.contains(one.name.as_str()));
    let own = own.iter().map(|one| line(one, true));
    let others = others.map(|one| line(&one, false));
    json!({
        "server_answered": answered,
        "creators": own.chain(others).collect::<Vec<_>>(),
    })
}

fn line(declaration: &Declaration, built_in: bool) -> Value {
    let mut line = json!(declaration);
    line["built_in"] = built_in.into();
    line
}

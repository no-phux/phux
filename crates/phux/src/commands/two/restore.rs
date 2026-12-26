//! `phux restore` on a 2.0 server: start what a restart of the server ended,
//! and what an archive brought and nobody started yet.

use std::process::ExitCode;

use phux_client::org::KeyNames;
use phux_client_core::blocks::{Request, SessionView};
use phux_core::block::{Block, Outcome};
use phux_protocol::v2::terminal::starts_by_itself;
use serde_json::{Value, json};

use super::{Done, EXIT_USAGE, Refusal, Two, codes, not_yet};
use crate::commands::RestoreArgs;

/// A block, and why it was not started if it was not.
type Tried = (Block, Result<(), (&'static str, String)>);

pub(super) async fn run(mut two: Two, args: RestoreArgs) -> Done {
    if args.dry_run {
        return Err(not_yet("`--dry-run`"));
    }
    let lines = if let Some(name) = &args.session {
        vec![two.known_session(name).await?]
    } else {
        let mut host = two.link.host().await?;
        host.sessions.retain(|line| line.host == host.host);
        host.sessions
    };
    let mut tried = Vec::new();
    for line in &lines {
        two.watch(line).await?;
        let view = two.link.mirror().view();
        let blocks = view.into_iter().flat_map(SessionView::blocks);
        let blocks: Vec<_> = blocks.filter(|block| waits(block)).cloned().collect();
        for block in blocks {
            let started = two.start(&block).await?;
            tried.push((block, started));
        }
    }
    let names = KeyNames::new(tried.iter().map(|(block, _)| *block.key.as_bytes()));
    let is_all = tried.iter().all(|(_, started)| started.is_ok());
    if two.json {
        let entries: Vec<_> = tried.iter().map(|one| entry(&names, one)).collect();
        let document = json!({ "schema_version": 1, "restored": entries });
        let printed = crate::output::json(&document);
        return Ok(if is_all { printed } else { EXIT_USAGE.into() });
    }
    print(&names, &tried, &args);
    Ok(if is_all {
        ExitCode::SUCCESS
    } else {
        EXIT_USAGE.into()
    })
}

/// Whether it never ran, or ended with a server.
fn waits(block: &Block) -> bool {
    let Some(run) = &block.run else {
        return true;
    };
    let outcome = run.outcome.as_ref().and_then(|outcome| outcome.known());
    block.facts.can_run_again && outcome == Some(&Outcome::Unobserved)
}

fn entry(names: &KeyNames, (block, started): &Tried) -> Value {
    let key = names.display(*block.key.as_bytes());
    match started {
        Ok(()) => json!({
            "key": key,
            "result": "relaunched",
            "terminal_id": format!("@{}", block.alias.0),
        }),
        Err((code, message)) => json!({
            "key": key,
            "result": "refused",
            "code": code,
            "message": message,
            "review": null,
        }),
    }
}

fn print(names: &KeyNames, tried: &[Tried], args: &RestoreArgs) {
    if tried.is_empty() {
        outln!("Nothing to restore: no pane was ended by a server restart.");
        return;
    }
    let started = tried.iter().filter(|(_, started)| started.is_ok()).count();
    let count = match tried.len() {
        1 if started == 1 => "1 pane".to_owned(),
        all if started == all => format!("{all} panes"),
        1 => format!("{started} of 1 pane"),
        all => format!("{started} of {all} panes"),
    };
    let scope = args.session.as_ref();
    let scope = scope.map_or_default(|name| format!(" in {name}"));
    outln!("relaunched {count}{scope}");
    for (block, started) in tried {
        let (key, at) = (names.display(*block.key.as_bytes()), block.alias.0);
        match started {
            Ok(()) if args.verbose => outln!("  {key}  relaunched as @{at}"),
            Ok(()) => {}
            Err((_, why)) => outln!("  {key}  refused: {why}"),
        }
    }
}

impl Two {
    /// Start a block again, unless it is for a person to say so.
    async fn start(
        &mut self,
        block: &Block,
    ) -> Result<Result<(), (&'static str, String)>, Refusal> {
        let made_by = &block.made_by;
        let base = made_by.base.as_ref().unwrap_or(&made_by.flavor);
        if !starts_by_itself(made_by.creator.as_str(), base.as_str()) {
            let why = format!(
                "@{} runs a command, and nobody runs one again without being asked: press Enter \
                 in it",
                block.alias.0
            );
            return Ok(Err((codes::CONFIRMATION_REQUIRED, why)));
        }
        let request = Request::run_again(block.key, block.revision, None);
        match self.link.done(&request).await {
            Ok(_) => Ok(Ok(())),
            Err(why) if why.is_lost() => Err(why.into()),
            Err(why) => {
                let err = Refusal::from(why).err;
                Ok(Err((err.code, err.message)))
            }
        }
    }
}

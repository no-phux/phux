//! `phux restore`: start what a restart of the server ended,
//! and what an archive brought and nobody started yet.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_client::org::KeyNames;
use phux_client_core::blocks::{Request, SessionView};
use phux_core::block::{Block, Outcome};
use phux_protocol::v2::host::{REVIEW, Reviewed};
use serde_json::{Value, json};

use super::{Done, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::RestoreArgs;

const NOTHING: &str = "Nothing to restore: no pane was ended by a server restart.";
const REFUSED: &str = "refused: ";

/// What came of it, or a code and words for why nothing did.
pub(super) type Said<T> = Result<T, (&'static str, String)>;

/// A block, and why it was not started if it was not.
type Tried = (Block, Said<()>);

pub(super) async fn run(mut server: Server, args: RestoreArgs) -> Done {
    let lines = if let Some(name) = &args.session {
        vec![server.known_session(name).await?]
    } else {
        let mut host = server.link.host().await?;
        host.sessions.retain(|line| line.host == host.host);
        host.sessions
    };
    let mut tried = Vec::new();
    let mut would = Vec::new();
    for line in &lines {
        server.watch(line).await?;
        let view = server.link.mirror().view();
        let blocks = view.into_iter().flat_map(SessionView::blocks);
        let blocks: Vec<_> = blocks.filter(|block| waits(block)).cloned().collect();
        for block in blocks {
            if args.dry_run {
                let action = action(server.review(&block).await?);
                would.push((block, action));
            } else {
                let started = server.start(&block).await?;
                tried.push((block, started));
            }
        }
    }
    if args.dry_run {
        return Ok(tell(&would, server.json));
    }
    let names = KeyNames::new(tried.iter().map(|(block, _)| *block.key.as_bytes()));
    let is_all = tried.iter().all(|(_, started)| started.is_ok());
    if server.json {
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

/// What starting it would do, on one line.
fn action(said: Said<Reviewed>) -> String {
    match said {
        Err((_, why)) => format!("{REFUSED}{why}"),
        Ok(said) if said.argv.is_empty() => "shell".to_owned(),
        Ok(said) => {
            let command = phux_core::escape_command(&said.argv);
            if said.needs_owner {
                format!("{REFUSED}only a person has this run again: {command}")
            } else {
                format!("run: {command}")
            }
        }
    }
}

/// `--dry-run`, as 1.x prints it.
fn tell(would: &[(Block, String)], json: bool) -> ExitCode {
    let names = KeyNames::new(would.iter().map(|(block, _)| *block.key.as_bytes()));
    let name = |block: &Block| names.display(*block.key.as_bytes());
    if json {
        let entries = would.iter();
        let entries =
            entries.map(|(block, action)| json!({ "key": name(block), "action": action }));
        let entries: Vec<_> = entries.collect();
        return crate::output::json(
            &json!({ "schema_version": 1, "dry_run": true, "restored": entries }),
        );
    }
    if would.is_empty() {
        outln!("{NOTHING}");
        return ExitCode::SUCCESS;
    }
    let is_done = |(_, action): &&(Block, String)| !action.starts_with(REFUSED);
    let done = would.iter().filter(is_done).count();
    outln!("would relaunch {}", panes(done, would.len()));
    for (block, action) in would {
        outln!("  {}  {action}", name(block));
    }
    ExitCode::SUCCESS
}

/// So many of these.
fn panes(done: usize, all: usize) -> String {
    let panes = if all == 1 { "pane" } else { "panes" };
    if done == all {
        format!("{all} {panes}")
    } else {
        format!("{done} of {all} {panes}")
    }
}

/// How a person reads what a block runs, and says yes to it.
pub(super) fn how_to_agree(key: &str) -> String {
    format!("phux relaunch {key} --approve-raw")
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
            "review": (*code == codes::CONFIRMATION_REQUIRED).then(|| how_to_agree(&key)),
        }),
    }
}

fn print(names: &KeyNames, tried: &[Tried], args: &RestoreArgs) {
    if tried.is_empty() {
        outln!("{NOTHING}");
        return;
    }
    let started = tried.iter().filter(|(_, started)| started.is_ok()).count();
    let count = panes(started, tried.len());
    let scope = args.session.as_ref();
    let scope = scope.map_or_default(|name| format!(" in {name}"));
    outln!("relaunched {count}{scope}");
    for (block, started) in tried {
        let (key, at) = (names.display(*block.key.as_bytes()), block.alias.0);
        match started {
            Ok(()) if args.verbose => outln!("  {key}  relaunched as @{at}"),
            Ok(()) => {}
            Err((code, why)) => {
                outln!("  {key}  {REFUSED}{why}");
                if *code == codes::CONFIRMATION_REQUIRED {
                    outln!(
                        "  {key}  read what it runs and agree: {}",
                        how_to_agree(&key)
                    );
                }
            }
        }
    }
}

fn said<T>(answer: Result<T, LinkError>) -> Result<Said<T>, Refusal> {
    match answer {
        Ok(answer) => Ok(Ok(answer)),
        Err(why) if why.is_lost() => Err(why.into()),
        Err(why) => {
            let err = Refusal::from(why).err;
            Ok(Err((err.code, err.message)))
        }
    }
}

impl Server {
    /// What a block would run.
    pub(super) async fn review(&mut self, block: &Block) -> Result<Said<Reviewed>, Refusal> {
        let asked = json!({ "block": block.key });
        let answer = self.link.read_host(REVIEW, &asked).await;
        said(answer.and_then(|answer| {
            serde_json::from_value(answer).map_err(|why| LinkError::Nonsense(why.to_string()))
        }))
    }

    /// Start a block again. The server that has just started may have done so.
    async fn start(&mut self, block: &Block) -> Result<Said<()>, Refusal> {
        let started = self.try_start(block).await?;
        let row = self.view()?.block(block.key);
        let run = row.and_then(|row| row.run.as_ref());
        let runs = run.is_some_and(|run| run.state.may_be_running());
        Ok(if runs { Ok(()) } else { started })
    }

    /// Start a block again, unless it is for a person to say so.
    async fn try_start(&mut self, block: &Block) -> Result<Said<()>, Refusal> {
        let review = match self.review(block).await? {
            Ok(review) => review,
            Err(why) => return Ok(Err(why)),
        };
        if review.needs_owner {
            let at = block.alias.0;
            let why = format!("only a person has @{at} run again: press Enter in it");
            return Ok(Err((codes::CONFIRMATION_REQUIRED, why)));
        }
        let request = Request::run_reviewed(block.key, block.revision, review.options_digest);
        said(self.link.done(&request).await.map(drop))
    }
}

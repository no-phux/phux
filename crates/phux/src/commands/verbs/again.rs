//! `phux relaunch`.

use std::io::IsTerminal as _;
use std::process::ExitCode;

use phux_client::blocks::Asker;
use phux_client_core::blocks::Request;
use phux_core::block::BlockKey;
use phux_protocol::v2::host::Reviewed;
use serde_json::json;

use super::restore::how_to_agree;
use super::{Done, Refusal, Server, codes};
use crate::commands::RelaunchArgs;
use crate::commands::attach::far::{as_written, asked};
use crate::commands::confirm::{NOT_CONFIRMED, confirmed_for};
use crate::commands::json_err::CliError;
use crate::commands::pair::what_it_runs;
use crate::exit_codes::EXIT_FAILURE;

/// A command that only a person has run again needs `--approve-raw`, which
/// shows it and waits for their yes. Anything else is just started.
pub(super) async fn run(mut server: Server, args: RelaunchArgs) -> Done {
    let target = &args.target;
    if args.approve_raw && !std::io::stdin().is_terminal() {
        let hint = "nothing was started; run it from an interactive terminal (there is no --yes)";
        return Err(unread("running a command again needs a typed yes", hint));
    }
    let key = server.block_in_view(target).await?;
    let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
    let block = server.view()?.block(key).ok_or_else(gone)?;
    let (at, seen, session) = (
        super::asks::at_of(block.alias.0),
        block.revision,
        block.session,
    );
    let run = block.run.as_ref();
    let last = run.map(|run| run.id.0);
    if let Some(after) = args.after.filter(|after| Some(*after) != last) {
        return Err(ran_since(target, after, last));
    }
    let request = if run.is_none_or(|run| !run.state.may_be_running()) {
        let block = block.clone();
        match server.review(&block).await? {
            // Who may start it may not read what it runs, and then the server
            // knows whether they may.
            Err((codes::PERMISSION_DENIED, _)) if !args.approve_raw => {
                Request::run_again(key, seen, None)
            }
            Err((code, why)) => {
                return Err(Refusal::new(code, format!("relaunch: {why}"), "", 2));
            }
            Ok(read) => {
                if let Err(code) = agrees(&server, key, &read, &args)? {
                    return Ok(code);
                }
                Request::run_reviewed(key, seen, read.options_digest)
            }
        }
    } else {
        // The server says why not. It would do so too if it ended meanwhile.
        Request::run_again(key, seen, None)
    };
    server.done(&request).await?;
    if server.json {
        // What was read before does not have the new run yet. It was started
        // all the same if this read fails.
        let is_read = server.link.watch(session).await.is_ok();
        let view = server.link.mirror().view().filter(|_| is_read);
        let block = view.and_then(|view| view.block(key));
        let run = block.and_then(|block| block.run.as_ref());
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "verb": "relaunch",
            "target": as_written(target),
            "key": format!("^{key}"),
            "terminal_id": at,
            "run": run.map(|run| run.id.0),
        })));
    }
    outln!("relaunched {} as {at}", as_written(target));
    Ok(ExitCode::SUCCESS)
}

/// It ran since the run `after`, and `last` was the last.
fn ran_since(target: &str, after: u64, last: Option<u64>) -> Refusal {
    let last = last.map_or_else(
        || "it never ran".to_owned(),
        |last| format!("its last run is {last}"),
    );
    let why = format!("relaunch: {target} was not started: {last}, and not {after}");
    let hint = "whoever asked for it before may have started it: look at how that run went";
    let error = CliError::new(codes::CLI_ERROR, why, hint).with_cause_code("ran_since");
    Refusal::from_error(error, EXIT_FAILURE)
}

fn unread(why: &str, hint: &str) -> Refusal {
    let why = format!("relaunch: {why}");
    Refusal::new(codes::CONFIRMATION_REQUIRED, why, hint, NOT_CONFIRMED)
}

/// [`agree`], for who asks here.
fn agrees(
    server: &Server,
    key: BlockKey,
    read: &Reviewed,
    args: &RelaunchArgs,
) -> Result<Result<(), ExitCode>, Refusal> {
    let is_refused = read.needs_owner && !read.may_agree;
    if is_refused && *server.link.asker() == Asker::Unconfirmed {
        let why = "only a person has it run again, and phux can't tell which program asks";
        let hint = if cfg!(target_os = "macos") {
            "ask from a terminal outside of phux"
        } else {
            "run phux's server where it sees your processes: not in another container"
        };
        return Err(unread(why, hint));
    }
    agree(key, &args.target, read, args)
}

/// Whether this may be started. A person who has to agree reads all of it
/// first.
fn agree(
    key: BlockKey,
    target: &str,
    read: &Reviewed,
    args: &RelaunchArgs,
) -> Result<Result<(), ExitCode>, Refusal> {
    if !read.needs_owner {
        return Ok(Ok(()));
    }
    if !read.may_agree {
        let why = format!(
            "only a person has {target} run again, and not a program that was started in a block"
        );
        let hint = "press Enter in it, or relaunch it from a terminal outside of phux";
        return Err(unread(&why, hint));
    }
    if !args.approve_raw {
        let why = format!("only a person has {target} run again");
        // From another computer a change goes only by the number.
        let named = asked().map_or_else(|| format!("^{key}"), |_| as_written(target));
        let how = how_to_agree(&named);
        let hint = format!("see what it runs and approve it at a terminal: `{how}`");
        return Err(unread(&why, &hint));
    }
    let place = asked().map_or_else(|| "this computer".to_owned(), |there| format!("'{there}'"));
    eprintln!("This runs again on {place}:");
    for line in what_it_runs(read) {
        eprintln!("  {line}");
    }
    let action = format!("run {target} again");
    Ok(confirmed_for(args.json, false, &action))
}

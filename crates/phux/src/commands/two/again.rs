//! `phux relaunch` on a 2.0 server.

use std::io::IsTerminal as _;
use std::process::ExitCode;

use phux_client::blocks::Asker;
use phux_client_core::blocks::Request;
use phux_core::block::BlockKey;
use phux_protocol::v2::host::Reviewed;
use serde_json::json;

use super::restore::how_to_agree;
use super::{Done, Refusal, Two, codes};
use crate::commands::RelaunchArgs;
use crate::commands::confirm::{NOT_CONFIRMED, confirmed_for};
use crate::exit_codes::EXIT_FAILURE;

/// A command that only a person has run again needs `--approve-raw`, which
/// shows it and waits for their yes. Anything else is just started.
pub(super) async fn run(mut two: Two, args: RelaunchArgs) -> Done {
    let target = &args.target;
    if args.approve_raw && !std::io::stdin().is_terminal() {
        let hint = "nothing was started; run it from an interactive terminal (there is no --yes)";
        return Err(unread("running a command again needs a typed yes", hint));
    }
    let key = two.block_in_view(target).await?;
    let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
    let block = two.view()?.block(key).ok_or_else(gone)?;
    let (at, seen) = (format!("@{}", block.alias.0), block.revision);
    let run = block.run.as_ref();
    let request = if run.is_none_or(|run| !run.state.may_be_running()) {
        let block = block.clone();
        let read = two.review(&block).await?;
        let read =
            read.map_err(|(code, why)| Refusal::new(code, format!("relaunch: {why}"), "", 2))?;
        let is_refused = read.needs_owner && !read.may_agree;
        if is_refused && *two.link.asker() == Asker::Unconfirmed {
            let why = "only a person has it run again, and phux can't tell which program asks";
            let hint = "run phux's server where it sees your processes: not in another container";
            return Err(unread(why, hint));
        }
        if let Err(code) = agree(key, target, &read, &args)? {
            return Ok(code);
        }
        Request::run_reviewed(key, seen, read.options_digest)
    } else {
        // The server says why not. It would do so too if it ended meanwhile.
        Request::run_again(key, seen, None)
    };
    two.done(&request).await?;
    if two.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "verb": "relaunch",
            "target": target,
            "key": format!("^{key}"),
            "terminal_id": at,
        })));
    }
    outln!("relaunched {target} as {at}");
    Ok(ExitCode::SUCCESS)
}

fn unread(why: &str, hint: &str) -> Refusal {
    let why = format!("relaunch: {why}");
    Refusal::new(codes::CONFIRMATION_REQUIRED, why, hint, NOT_CONFIRMED)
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
        let how = how_to_agree(&format!("^{key}"));
        let hint = format!("see what it runs and approve it at a terminal: `{how}`");
        return Err(unread(&why, &hint));
    }
    eprintln!("This runs again on this computer:");
    for line in lines(read) {
        eprintln!("  {line}");
    }
    let action = format!("run {target} again");
    Ok(confirmed_for(args.json, false, &action))
}

/// What a person reads. Nothing in it can act on their terminal.
fn lines(read: &Reviewed) -> Vec<String> {
    let shown = |text: &String| phux_core::escape_command(std::slice::from_ref(text));
    let mut lines = vec![phux_core::escape_command(&read.argv)];
    let folder = read.directory.as_ref();
    lines.extend(folder.map(|folder| format!("in {}", shown(folder))));
    if !read.env_names.is_empty() {
        let names = phux_core::escape_command(&read.env_names);
        lines.push(format!("with these set in its environment: {names}"));
    }
    lines.extend(read.note.as_ref().map(shown));
    lines
}

#[cfg(test)]
mod tests {
    use phux_protocol::v2::Revision;

    use super::*;

    #[test]
    fn what_a_person_reads_is_whole_and_harmless() {
        let read = Reviewed {
            argv: vec!["make".into(), "\u{1b}[2J".into()],
            directory: Some("/a b".into()),
            env_names: vec!["TOKEN".into()],
            note: Some("it\nbegins".into()),
            needs_owner: true,
            may_agree: true,
            revision: Revision(1),
            options_digest: [0; 32],
        };
        let lines = lines(&read);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("make ") && lines[0].contains("[2J"));
        assert!(!lines.concat().contains(char::is_control), "{lines:?}");
        assert!(lines[1].contains("/a b") && lines[2].ends_with("TOKEN"));
    }
}

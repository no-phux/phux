//! `phux spawn --satellite BOX --target @1`: a terminal that runs on a linked
//! computer and has its tile here.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::blocks::terminal;
use phux_core::resource::TerminalLaunch;

use super::open::{keeps, named, put, where_to};
use super::place::{beside, linked_there};
use super::{Done, EXIT_USAGE, Refusal, Server, codes, old, without};
use crate::commands::attach::far;
use crate::commands::{NotifyModeArg, SpawnArgs, SpawnSplit};

pub(super) async fn spawn(mut here: Server, computer: &str, args: SpawnArgs) -> Done {
    const LATER: &str = "make it with `--target` and a block there, such as `box/@1`; \
                         `phux insert-pane` then shows it here";
    without(&[
        ("--app with --satellite", args.app.is_some(), LATER),
        ("--window with --satellite", args.window.is_some(), LATER),
        ("--display with --satellite", args.display, LATER),
        ("--parent with --satellite", args.parent.is_some(), LATER),
    ])?;
    // The target was on another computer, and this runs there by now.
    let target = args.target.as_deref().filter(|_| far::asked().is_none());
    let Some(target) = target else {
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            "`--satellite` needs `--target` with a pane of this computer",
            "`--target @N` says beside which pane it is shown; with one there, such as `box/@1`, \
             leave out `--satellite`",
            EXIT_USAGE,
        ));
    };
    let operation = named(args.idempotency_key.as_deref())?;
    let target = here.one(target).await?;
    let place = beside(target.key, args.split, args.ratio)?;
    let mut there = linked_there(&here, computer).await?;
    // A folder of this computer means nothing on another, so none is given.
    let mut block = terminal(TerminalLaunch {
        argv: args.command,
        cwd: args.cwd.map(PathBuf::from),
        ..TerminalLaunch::default()
    })?;
    keeps(&mut block, args.retain.is_some(), None);
    block.block.notices = args.notify.map(NotifyModeArg::notices);
    let tab = where_to(&mut there, None, None, SpawnSplit::Vertical, 0.5).await;
    let made = put(&mut there, block, operation, tab).await;
    let mut made = made.map_err(|why| of_there(why, computer))?;
    made.satellite = Some(computer.to_owned());
    let number = made.terminal_id.unwrap_or_default();
    let at = format!("{computer}/@{number}");
    if let Some(row) = &mut made.block {
        row.at = Some(at.clone());
    }
    if made.session.is_some() {
        let made_there = format!("@{number}");
        let shown = here.shows(&mut there, &made_there, place, operation);
        let shown = shown.await.map_err(|why| {
            let message = format!("{at} runs, but is not shown here: {}", why.err.message);
            let remedy = format!("`phux insert-pane @{} {at}` shows it", target.number);
            Refusal::new(why.err.code, message, remedy, why.exit)
        })?;
        made.shown_as = Some(shown.number);
    }
    if here.json {
        return Ok(crate::output::json(&made));
    }
    match (made.session, made.shown_as) {
        (Some(session), Some(tile)) => created!(
            at,
            "made {at} in {session}, shown as @{tile} beside @{}",
            target.number
        ),
        _ => created!(at, "made {at}, which has ended"),
    }
    Ok(ExitCode::SUCCESS)
}

/// `put` names a block and its server as those here. A person who followed that would remove a block
/// of this computer.
fn of_there(mut why: Refusal, computer: &str) -> Refusal {
    if why.err.code == codes::UNSUPPORTED_SERVER {
        return old::older_at(Some(computer));
    }
    if why.err.code == codes::SPAWN_FAILED {
        let there = format!("{computer}/@");
        why.err.message = why.err.message.replacen('@', &there, 1);
        why.err.remedy = why.err.remedy.replace('@', &there);
    }
    why
}

//! `phux mission start`: one agent in a tab of its own, for one task.

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::block::{CloseTarget, PlaceAt};
use phux_protocol::v2 as wire;
use phux_resource::now_unix_ms;
use uuid::Uuid;

use super::super::{Done, EXIT_FAILURE, Refusal, Server, codes, no_acp, open, refusals};
use super::meant::found;
use super::record::{Mission, Starting, Task};
use super::steps::is_to_do;
use crate::commands::LaunchArgs;
use crate::commands::launch::{self, Ready};

/// A start that has not said which block it made is taken for lost after this.
const STARTS_WITHIN_MS: u64 = 30_000;

/// What the agent is told. The brief is not in it: the agent reads that with
/// phux, so it is on no command line and no shell sees it. One that starts by
/// itself reads what its owner `seen`, or nothing.
fn first_words(number: u32, session: &str, seen: Option<&str>) -> String {
    let session = phux_core::escape_command(&[session.to_owned()]);
    let seen = seen.map_or_default(|seen| format!(" --seen {seen}"));
    format!(
        "You do task {number} of a phux mission. Read it with `phux mission show {number} -s \
         {session}{seen}`. While you work, say in one line how it goes with `phux mission say TEXT`. \
         When it is finished, run `phux mission done -- CHECK` with the command that proves it."
    )
}

pub(super) async fn start(
    mut server: Server,
    mission: Mission,
    number: u32,
    seen: Option<&str>,
    mut launch: LaunchArgs,
) -> Done {
    let task = found(&mission, number)?;
    task.is_as_seen(number, seen)?;
    let title = task.title.clone();
    let board = server.board(mission.clone()).await?;
    let (doer, left) = (board.who_is_at(number), board.left_by(number));
    let killed = board.closing(number);
    launch
        .extra
        .push(first_words(number, &mission.session, seen));
    let ready = match launch::prepare(launch) {
        Ready::Done(code) => return Ok(code),
        Ready::Native => return Err(no_acp()),
        Ready::Terminal(ready) => ready,
    };
    let restore = ready.restore().map_err(|why| {
        let message = format!("could not encode agent session provenance: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    let cwd = Some(ready.cwd().to_path_buf());
    let mut opening = open::opening(ready.argv().to_vec(), cwd, ready.env(), restore)?;
    // How it ended is there to be read.
    open::keeps(&mut opening, true, None);

    let mine = Starting {
        operation: wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes()),
        at: now_unix_ms(),
    };
    let lost = found(&mission, number)?.starting;
    // One that was asked for, and whose answer never came.
    let before = match lost {
        Some(lost) => server.done_before(Some(lost.operation)).await?,
        None => None,
    };
    let change = |task: &mut Task| {
        is_to_do(number, task)?;
        is_free(number, task, doer.as_deref(), lost)?;
        task.is_as_seen(number, seen)?;
        task.starting = Some(mine);
        Ok(())
    };
    server.change_task(mission.at, number, change).await?;
    let applied = if let Some(before) = before.filter(|done| !done.blocks.is_empty()) {
        before
    } else {
        let at = PlaceAt::NewTab {
            session: same(&mission.at).map_err(LinkError::from)?,
            index: None,
            name: Some(title),
        };
        let request = Request::open(&opening, at, None);
        match server.make(Some(mine.operation), &request).await {
            Ok(applied) => applied,
            Err(why) => {
                let why = Refusal::from(why);
                if !refusals::is_unknown(&why) {
                    let change = |task: &mut Task| {
                        task.starting = task.starting.filter(|one| *one != mine);
                        Ok(())
                    };
                    server.change_task(mission.at, number, change).await?;
                }
                return Err(why);
            }
        }
    };
    let block = applied.blocks.first().map(|made| made.block);
    let change = |task: &mut Task| {
        if task.starting == Some(mine) {
            task.is_done_by(block);
            task.opened = block;
        }
        Ok(())
    };
    server.change_task(mission.at, number, change).await?;
    // Only now, so that one is there to be read when this start is refused.
    let left = left.into_iter().map(CloseTarget::Block);
    let left = left.map(Request::close_if_empty);
    // Undoing that kill would give the task a second agent.
    let killed = killed.map(|block| Request::close(CloseTarget::Block(block), 0));
    for close in left.chain(killed) {
        if let Err(why) = server.done(&close).await {
            tracing::debug!(why = why.err.message, "the block before stays");
        }
    }
    // Says so when its program did not start.
    let made = server.made(&applied).await?;
    let at = made.terminal_id.map_or_default(|id| format!(" in @{id}"));
    server.tell(mission, number, &format!("started{at}")).await
}

/// Refuse to start a second one on a task.
fn is_free(
    number: u32,
    task: &Task,
    doer: Option<&str>,
    lost: Option<Starting>,
) -> Result<(), Refusal> {
    let refused = |message: String, remedy: String| {
        let code = codes::MISSION_ALREADY_STARTED;
        Err(Refusal::new(code, message, remedy, EXIT_FAILURE))
    };
    if let Some(at) = doer {
        return refused(
            format!("{at} does task {number} already"),
            format!("`phux mission show {number}` says how it goes; `phux kill {at}` ends it"),
        );
    }
    let is_new = |one: Starting| {
        Some(one) != lost || now_unix_ms().saturating_sub(one.at) < STARTS_WITHIN_MS
    };
    if task.starting.is_some_and(is_new) {
        return refused(
            format!("task {number} is being started"),
            "look at `phux mission`, and try again in half a minute".to_owned(),
        );
    }
    Ok(())
}

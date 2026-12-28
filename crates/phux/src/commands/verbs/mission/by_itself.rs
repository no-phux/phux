//! `phux mission auto`: let the board start the next task by itself.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_protocol::v2 as wire;
use serde_json::{Value, json};

use super::super::asks::written;
use super::super::{Done, EXIT_USAGE, Refusal, Server, codes};
use super::creator::{AUTO, AUTO_ADD, AUTO_OFF, CREATOR, FORMAT, how_many};
use super::document::numbers;
use super::record::{Mission, Task};
use super::{SCHEMA_VERSION, open};

impl Server {
    /// The boards that show this mission.
    async fn boards_of(&mut self, mission: &Mission) -> Result<Vec<wire::BlockRef>, Refusal> {
        let session = same(&mission.at).map_err(LinkError::from)?;
        self.keep(session).await?;
        let blocks = self.view()?.blocks().filter(|block| {
            let is_over = block.run.as_ref().is_none_or(|run| run.outcome.is_some());
            block.session == session && block.made_by.creator.as_str() == CREATOR && !is_over
        });
        let keys: Vec<_> = blocks.map(|block| block.key).collect();
        let host = self.host().await?.host;
        let each = keys.iter().map(|key| {
            let block = same(key).map_err(LinkError::from)?;
            Ok(wire::BlockRef { host, block })
        });
        each.collect()
    }

    async fn press(
        &mut self,
        board: wire::BlockRef,
        method: &str,
        args: &Value,
    ) -> Result<(), Refusal> {
        let args = wire::Opaque::new(FORMAT, written(args)?);
        self.link.call_block(board, method, args, false).await?;
        Ok(())
    }

    /// On the first board that can: one starts nothing, or another agent than is
    /// wanted. A new one if there is none, or none for the agent that was named.
    async fn turn_on(
        &mut self,
        boards: Vec<wire::BlockRef>,
        mission: &Mission,
        args: &Value,
        with: Option<String>,
    ) -> Result<(), Refusal> {
        let mut refused = None;
        for board in boards {
            match self.press(board, AUTO, args).await {
                Ok(()) => return Ok(()),
                Err(why) => refused = Some(why),
            }
        }
        if let Some(why) = refused.filter(|_| with.is_none()) {
            return Err(why);
        }
        let board = open::made(self, mission, with).await?;
        self.press(board, AUTO, args).await
    }

    /// A task that the owner adds is one that they have seen. The board of
    /// anybody else keeps it apart, and says so.
    pub(super) async fn let_start(&mut self, mission: &Mission, number: u32, task: &Task) {
        let args = json!({ "task": number.to_string(), "print": task.print() });
        for board in self.boards_of(mission).await.unwrap_or_default() {
            if let Err(why) = self.press(board, AUTO_ADD, &args).await {
                tracing::debug!(why = why.err.message, "a new task waits on the board");
            }
        }
    }
}

pub(super) async fn auto(
    mut server: Server,
    mission: Mission,
    most: &str,
    with: Option<String>,
) -> Done {
    let boards = server.boards_of(&mission).await?;
    if most == "off" {
        for board in boards {
            server.press(board, AUTO_OFF, &json!({})).await?;
        }
        return Ok(say(&server, None, &[], &[]));
    }
    let most = how_many(most).map_err(|why| {
        let remedy = "`phux mission auto 1` starts one after another";
        Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE)
    })?;
    let look = server.board(mission.clone()).await?.look();
    let mut args = json!({ "most": most.to_string(), "print": look.print() });
    if let Some(with) = &with {
        args["with"] = json!(with);
    }
    server.turn_on(boards, &mission, &args, with).await?;
    let open: Vec<_> = look.open().map(|task| task.number).collect();
    let is_brief = |(number, task): &&(u32, Task)| open.contains(number) && !task.brief.is_empty();
    let briefs = mission.tasks.iter().filter(is_brief);
    let briefs: Vec<_> = briefs.map(|(number, _)| *number).collect();
    Ok(say(&server, Some(most), &open, &briefs))
}

fn say(server: &Server, most: Option<u32>, tasks: &[u32], briefs: &[u32]) -> ExitCode {
    if server.json {
        let auto = json!({ "most": most, "tasks": tasks, "briefs": briefs });
        return crate::output::json(&json!({ "schema_version": SCHEMA_VERSION, "auto": auto }));
    }
    let Some(most) = most else {
        outln!("no task starts by itself; what runs goes on");
        return ExitCode::SUCCESS;
    };
    let each = if tasks.is_empty() {
        "none yet".to_owned()
    } else {
        numbers(tasks)
    };
    outln!("starts by itself, {most} at once: {each}. `phux mission auto off` stops it");
    if let Some(first) = briefs.first() {
        let each = numbers(briefs);
        outln!("with a brief: {each}. `phux mission show {first}` shows it");
    }
    ExitCode::SUCCESS
}

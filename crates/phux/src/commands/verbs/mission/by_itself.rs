//! `phux mission auto`: let the board start the next task by itself.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_protocol::v2 as wire;
use serde_json::{Value, json};

use super::super::asks::written;
use super::super::{Done, EXIT_USAGE, Refusal, Server, codes};
use super::auto::Look;
use super::creator::{AUTO, AUTO_ADD, AUTO_OFF, CREATOR, FORMAT, MOST};
use super::record::{Mission, Task};
use super::{SCHEMA_VERSION, open};

/// How many at once; none for `off`.
fn how_many(said: &str) -> Result<Option<u32>, Refusal> {
    if said == "off" {
        return Ok(None);
    }
    let most = said.parse().ok().filter(|most| (1..=MOST).contains(most));
    most.map(Some).ok_or_else(|| {
        let message = format!("say how many agents at once, 1 to {MOST}, or `off`");
        let remedy = "`phux mission auto 1` starts one after another";
        Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_USAGE)
    })
}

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
    said: &str,
    with: Option<String>,
) -> Done {
    let most = how_many(said)?;
    let boards = server.boards_of(&mission).await?;
    let Some(most) = most else {
        for board in boards {
            server.press(board, AUTO_OFF, &json!({})).await?;
        }
        return Ok(say(&server, None, &[]));
    };
    let look = Look::at(&server.board(mission.clone()).await?);
    let board = match boards.first() {
        Some(board) => *board,
        None => open::made(&mut server, &mission, with).await?,
    };
    let args = json!({ "most": most.to_string(), "print": look.print() });
    server.press(board, AUTO, &args).await?;
    let tasks: Vec<_> = look.open().map(|task| task.number).collect();
    Ok(say(&server, Some(most), &tasks))
}

fn say(server: &Server, most: Option<u32>, tasks: &[u32]) -> ExitCode {
    if server.json {
        let auto = json!({ "most": most, "tasks": tasks });
        return crate::output::json(&json!({ "schema_version": SCHEMA_VERSION, "auto": auto }));
    }
    match most {
        None => outln!("no task starts by itself; what runs goes on"),
        Some(most) => {
            let each: Vec<_> = tasks.iter().map(u32::to_string).collect();
            let each = if each.is_empty() {
                "none yet".to_owned()
            } else {
                each.join(", ")
            };
            outln!("starts by itself, {most} at once: {each}. `phux mission auto off` stops it");
        }
    }
    ExitCode::SUCCESS
}

//! What `phux mission` shows of all missions, of one, and of one task.

use std::io::IsTerminal as _;
use std::process::ExitCode;

use phux_protocol::v2 as wire;
use phux_resource::creator;
use serde_json::{Value, json};

use super::super::{Done, Refusal, Server, codes};
use super::board::Board;
use super::meant::found;
use super::record::{Mission, Task};
use super::{SCHEMA_VERSION, told, watch};
use crate::human::printable;

/// The mission that is meant, or all of them when none is.
pub(super) async fn show_all(mut server: Server, named: Option<&str>, watch: bool) -> Done {
    let only = match server.mission(named).await {
        Ok(mission) => Some(mission.at),
        Err(why) if named.is_none() && why.err.code == codes::AMBIGUOUS_TARGET => None,
        Err(why) => return Err(why),
    };
    if watch {
        return watch::follow(server, only).await;
    }
    show(&mut server, only).await
}

pub(super) async fn boards(
    server: &mut Server,
    only: Option<wire::SessionKey>,
) -> Result<Vec<Board>, Refusal> {
    let mut boards = Vec::new();
    for mission in server.missions().await? {
        if only.is_none_or(|only| only == mission.at) {
            boards.push(server.board(mission).await?);
        }
    }
    Ok(boards)
}

pub(super) fn document(boards: &[Board]) -> Value {
    let missions: Vec<_> = boards.iter().map(Board::json).collect();
    json!({ "schema_version": SCHEMA_VERSION, "missions": missions })
}

pub(super) fn text(boards: &[Board]) -> Vec<String> {
    let colour = crate::output::color_enabled(std::io::stdout().is_terminal());
    let boards: Vec<_> = boards.iter().map(|board| board.lines(colour)).collect();
    boards.join(&String::new())
}

pub(super) async fn show(server: &mut Server, only: Option<wire::SessionKey>) -> Done {
    let boards = boards(server, only).await?;
    if server.json {
        return Ok(crate::output::json(&document(&boards)));
    }
    for line in text(&boards) {
        outln!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

/// What an agent reads that was started by itself: the words that the owner
/// said yes to, and nothing that anybody said since.
fn show_seen(server: &Server, number: u32, task: &Task, seen: &str) -> Done {
    task.is_as_seen(number, Some(seen))?;
    // As the board showed them.
    let plain = |line: &str| printable(line).replace(creator::is_unseen, "");
    let brief: Vec<_> = task.brief.lines().map(plain).collect();
    let (title, brief) = (plain(&task.title), brief.join("\n"));
    if server.json {
        return Ok(told(
            &json!({ "task": number, "title": title, "brief": brief }),
        ));
    }
    outln!("The words of task {number}, as the owner of this mission saw them:\n\n{title}");
    if !brief.is_empty() {
        outln!("\n{brief}");
    }
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn show_task(
    mut server: Server,
    mission: Mission,
    number: Option<u32>,
    seen: Option<&str>,
) -> Done {
    let number = server.task(&mission, number).await?;
    if let Some(seen) = seen {
        return show_seen(&server, number, found(&mission, number)?, seen);
    }
    let board = server.board(mission).await?;
    let task = found(board.mission(), number)?;
    if server.json {
        return Ok(told(&board.task_json(number, task)));
    }
    for line in board.task_lines(number, task) {
        outln!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

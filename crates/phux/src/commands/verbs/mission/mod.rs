//! `phux mission`: a session with a goal, and who does what for it.
//!
//! The tasks are values of the session. What a task's block does is read from
//! the block each time and never written down, so there is nothing that could
//! be wrong about it after a restart. Any kind of block can do a task.

mod auto;
mod board;
mod by_itself;
mod creator;
mod document;
mod finish;
mod goal;
mod import;
mod meant;
mod open;
mod person;
mod proof;
mod record;
mod show;
mod start;
mod steps;
mod watch;

use std::io::Read as _;
use std::process::ExitCode;

use phux_protocol::wire::frame::ErrorCode;
use phux_resource::now_unix_ms;
use serde_json::{Value, json};

use self::finish::{finish, is_no_number};
use self::goal::new;
use self::meant::found;
use self::record::{Mission, Task, no_task};
use self::show::{show_all, show_task};
use self::steps::is_to_do;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::{LaunchArgs, MissionAction, MissionArgs, SpawnSplit};

pub(crate) use self::creator::{mission_boards, mission_declaration};

const NOT_FOUND: ErrorCode = ErrorCode::NotFound;
const SCHEMA_VERSION: u8 = 2;
/// Bytes of a goal, a title or what is said at once.
const LONGEST_LINE: usize = 2000;
/// It leaves room for what is said and proved.
const LONGEST_BRIEF: usize = 48 * 1024;

pub(super) async fn run(mut server: Server, args: MissionArgs) -> Done {
    let named = args.session.as_deref();
    let Some(action) = args.action else {
        return show_all(server, named, args.watch).await;
    };
    if let MissionAction::New { goal } = action {
        return new(server, named, &goal).await;
    }
    let mission = server.mission(named).await?;
    match action {
        MissionAction::New { .. } => Ok(ExitCode::SUCCESS),
        MissionAction::Import { repo } => import::import(server, mission, repo.as_deref()).await,
        MissionAction::Add { title, brief } => add(server, &mission, title, brief).await,
        MissionAction::Show { task, seen } => {
            show_task(server, mission, task, seen.as_deref()).await
        }
        MissionAction::Start {
            task,
            integration,
            cwd,
            extra,
            seen,
        } => {
            let integration = integration.map_or_else(open::only_agent, Ok)?;
            let launch = LaunchArgs {
                integration: Some(integration),
                list: false,
                print: false,
                acp: false,
                session: None,
                json: crate::commands::JsonOpt { json: server.json },
                target: None,
                split: SpawnSplit::Vertical,
                ratio: 0.5,
                cwd,
                extra,
            };
            start::start(server, mission, task, seen.as_deref(), launch).await
        }
        MissionAction::Auto { most, with } => by_itself::auto(server, mission, &most, with).await,
        MissionAction::Board { with } => open::board(server, &mission, with).await,
        MissionAction::Take { task, block } => take(server, mission, task, block.as_deref()).await,
        MissionAction::Say { text, task } => {
            one_line("what is said", &text)?;
            let number = server.task(&mission, task.task).await?;
            let by = server.own_at().await?;
            let change = |task: &mut Task| {
                task.say(by.clone(), &text);
                Ok(())
            };
            server.change_task(mission.at, number, change).await?;
            server.tell(mission, number, "noted").await
        }
        MissionAction::Done { task, note, check } => {
            is_no_number(&check)?;
            let number = server.task(&mission, task.task).await?;
            finish(server, mission, number, note, &check).await
        }
        MissionAction::Drop { task } => {
            let change = |one: &mut Task| {
                is_to_do(task, one)?;
                one.dropped = Some(now_unix_ms());
                Ok(())
            };
            server.change_task(mission.at, task, change).await?;
            server.tell(mission, task, "dropped").await
        }
        MissionAction::Reopen { task } => {
            let by = server.own_at().await?;
            let change = |task: &mut Task| {
                task.reopen(by.clone());
                Ok(())
            };
            server.change_task(mission.at, task, change).await?;
            server.tell(mission, task, "open").await
        }
    }
}

fn told(task: &Value) -> ExitCode {
    crate::output::json(&json!({ "schema_version": SCHEMA_VERSION, "task": task }))
}

impl Server {
    /// Say what became of a task.
    async fn tell(&mut self, mission: Mission, number: u32, what: &str) -> Done {
        if !self.json {
            outln!("task {number}: {what}");
            return Ok(ExitCode::SUCCESS);
        }
        let mission = self.mission_at(mission.at, &mission.session).await?;
        let mission = mission.ok_or_else(|| no_task(number))?;
        let board = self.board(mission).await?;
        Ok(told(
            &board.task_json(number, found(board.mission(), number)?),
        ))
    }
}

async fn add(mut server: Server, mission: &Mission, title: String, brief: Option<String>) -> Done {
    one_line("the title", &title)?;
    let brief = match brief.as_deref() {
        Some("-") => {
            let mut text = String::new();
            let read = std::io::stdin().read_to_string(&mut text);
            read.map_err(|why| {
                let message = format!("the brief could not be read from stdin: {why}");
                Refusal::new(codes::IO, message, "pass `-m TEXT`", EXIT_FAILURE)
            })?;
            text
        }
        _ => brief.unwrap_or_default(),
    };
    if brief.len() > LONGEST_BRIEF {
        let message = format!("a brief has at most {LONGEST_BRIEF} bytes");
        let remedy = "put it into a file, and name the file in the brief";
        let code = codes::USAGE_ERROR;
        return Err(Refusal::new(code, message, remedy, EXIT_USAGE));
    }
    let task = Task {
        title,
        brief,
        ..Task::default()
    };
    let number = server.add_task(mission, &task).await?;
    server.let_start(mission, number, &task).await;
    if server.json {
        let mission = server.mission_at(mission.at, &mission.session).await?;
        let mission = mission.ok_or_else(|| no_task(number))?;
        return server.tell(mission, number, "").await;
    }
    let id = number.to_string();
    created!(
        id,
        "task {number}. Next: `phux mission start {number} INTEGRATION`"
    );
    Ok(ExitCode::SUCCESS)
}

/// A goal and a title stand in a list.
fn one_line<'a>(what: &str, text: &'a str) -> Result<&'a str, Refusal> {
    let text = text.trim();
    if !text.is_empty() && text.len() <= LONGEST_LINE && !text.contains(char::is_control) {
        return Ok(text);
    }
    let message = format!("{what} is one line of at most {LONGEST_LINE} bytes");
    let remedy = "what is longer goes into the brief of a task: `phux mission add TITLE -m BRIEF`";
    Err(Refusal::new(
        codes::USAGE_ERROR,
        message,
        remedy,
        EXIT_USAGE,
    ))
}

async fn take(mut server: Server, mission: Mission, number: u32, block: Option<&str>) -> Done {
    let block = server.block_to_change(block).await?;
    let change = |task: &mut Task| {
        is_to_do(number, task)?;
        task.is_done_by(Some(block.block));
        Ok(())
    };
    server.change_task(mission.at, number, change).await?;
    let what = format!("done by {}", super::asks::at_of(block.alias.0));
    server.tell(mission, number, &what).await
}

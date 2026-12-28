//! `phux mission`: a session with a goal, and who does what for it.
//!
//! The tasks are values of the session. What a task's block does is read from
//! the block each time and never written down, so there is nothing that could
//! be wrong about it after a restart. Any kind of block can do a task.

mod board;
mod creator;
mod document;
mod import;
mod open;
mod person;
mod proof;
mod record;
mod start;
mod steps;
mod watch;

use std::io::{IsTerminal as _, Read as _};
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::SessionLifetime;
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::now_unix_ms;
use serde_json::{Value, json};

use self::board::Board;
use self::record::{Finished, Mission, Task, no_task};
use self::steps::is_to_do;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes};
use crate::commands::{LaunchArgs, MissionAction, MissionArgs, SpawnSplit};
use crate::output::quoted;

pub(crate) use self::creator::{mission_boards, mission_declaration};

const NOT_FOUND: ErrorCode = ErrorCode::NotFound;
const SCHEMA_VERSION: u8 = 2;
/// Bytes of a goal, a title or what is said at once.
const LONGEST_LINE: usize = 2000;
/// It leaves room for what is said and proved.
const LONGEST_BRIEF: usize = 48 * 1024;

pub(super) async fn run(mut two: Two, args: MissionArgs) -> Done {
    let named = args.session.as_deref();
    let Some(action) = args.action else {
        return show_all(two, named, args.watch).await;
    };
    if let MissionAction::New { goal } = action {
        return new(two, named, &goal).await;
    }
    let mission = two.mission(named).await?;
    match action {
        MissionAction::New { .. } => Ok(ExitCode::SUCCESS),
        MissionAction::Import { repo } => import::import(two, mission, repo.as_deref()).await,
        MissionAction::Add { title, brief } => add(two, &mission, title, brief).await,
        MissionAction::Show { task } => show_task(two, mission, task).await,
        MissionAction::Start {
            task,
            integration,
            cwd,
            extra,
        } => {
            let integration = integration.map_or_else(open::only_agent, Ok)?;
            let launch = LaunchArgs {
                integration: Some(integration),
                list: false,
                print: false,
                acp: false,
                session: None,
                json: crate::commands::JsonOpt { json: two.json },
                target: None,
                split: SpawnSplit::Vertical,
                ratio: 0.5,
                cwd,
                extra,
            };
            start::start(two, mission, task, launch).await
        }
        MissionAction::Board { with } => open::board(two, &mission, with).await,
        MissionAction::Take { task, block } => take(two, mission, task, block.as_deref()).await,
        MissionAction::Say { text, task } => {
            one_line("what is said", &text)?;
            let number = two.task(&mission, task.task).await?;
            let by = two.own_at().await?;
            let change = |task: &mut Task| {
                task.say(by.clone(), &text);
                Ok(())
            };
            two.change_task(mission.at, number, change).await?;
            two.tell(mission, number, "noted").await
        }
        MissionAction::Done { task, note, check } => {
            is_no_number(&check)?;
            let number = two.task(&mission, task.task).await?;
            finish(two, mission, number, note, &check).await
        }
        MissionAction::Drop { task } => {
            let change = |one: &mut Task| {
                is_to_do(task, one)?;
                one.dropped = Some(now_unix_ms());
                Ok(())
            };
            two.change_task(mission.at, task, change).await?;
            two.tell(mission, task, "dropped").await
        }
        MissionAction::Reopen { task } => {
            let by = two.own_at().await?;
            let change = |task: &mut Task| {
                task.reopen(by.clone());
                Ok(())
            };
            two.change_task(mission.at, task, change).await?;
            two.tell(mission, task, "open").await
        }
    }
}

async fn show_task(mut two: Two, mission: Mission, number: Option<u32>) -> Done {
    let number = two.task(&mission, number).await?;
    let board = two.board(mission).await?;
    let task = found(board.mission(), number)?;
    if two.json {
        return Ok(told(&board.task_json(number, task)));
    }
    for line in board.task_lines(number, task) {
        outln!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

fn found(mission: &Mission, number: u32) -> Result<&Task, Refusal> {
    let mut tasks = mission.tasks.iter();
    let task = tasks.find(|(one, _)| *one == number);
    task.map(|(_, task)| task).ok_or_else(|| no_task(number))
}

fn told(task: &Value) -> ExitCode {
    crate::output::json(&json!({ "schema_version": SCHEMA_VERSION, "task": task }))
}

impl Two {
    /// `@7`, when this is typed in a block.
    async fn own_at(&mut self) -> Result<Option<String>, Refusal> {
        let own = self.own_block().await?;
        Ok(own.map(|own| format!("@{}", own.alias.0)))
    }

    /// All missions of this computer that this one may read.
    async fn missions(&mut self) -> Result<Vec<Mission>, Refusal> {
        let host = self.host().await?;
        let mut missions = Vec::new();
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            let session = &line.session;
            match self.mission_at(session.key, &session.name).await {
                Ok(mission) => missions.extend(mission),
                // One may see that a session is there and no more.
                Err(why) if why.err.code == codes::PERMISSION_DENIED => {}
                Err(why) => return Err(why),
            }
        }
        Ok(missions)
    }

    /// The mission that is meant: of the named session, else of the one that
    /// this is typed in, else the one whose task this block does, else the
    /// only one.
    async fn mission(&mut self, named: Option<&str>) -> Result<Mission, Refusal> {
        if let Some(name) = named {
            let session = self.known_session(name).await?.session.key;
            let mission = self.mission_at(session, name).await?;
            return mission.ok_or_else(|| {
                let message = format!("the session {} has no mission", quoted(name));
                let remedy = "`phux mission new GOAL -s SESSION` gives it one";
                Refusal::new(codes::MISSION_NOT_FOUND, message, remedy, EXIT_FAILURE)
            });
        }
        let own = self.own_block().await?;
        let mut missions = self.missions().await?;
        if let Some(own) = &own {
            let does = |mission: &Mission| {
                let mut tasks = mission.tasks.iter();
                tasks.any(|(_, task)| task.is_open() && task.block == Some(own.block))
            };
            let here = missions.iter().position(|one| one.at == own.session);
            if let Some(at) = here.or_else(|| missions.iter().position(does)) {
                return Ok(missions.swap_remove(at));
            }
        }
        match missions.len() {
            1 => Ok(missions.swap_remove(0)),
            0 => Err(Refusal::new(
                codes::MISSION_NOT_FOUND,
                "there is no mission yet",
                "`phux mission new GOAL` gives a session a goal",
                EXIT_FAILURE,
            )),
            _ => {
                let each = missions.iter().map(|one| quoted(&one.session));
                let all = each.collect::<Vec<_>>().join(", ");
                let message = format!("there are several missions: {all}");
                let remedy = "say which with `-s SESSION`";
                let code = codes::AMBIGUOUS_TARGET;
                Err(Refusal::new(code, message, remedy, EXIT_USAGE))
            }
        }
    }

    /// The task that is meant: the one with this number, else the one that
    /// this block does.
    async fn task(&mut self, mission: &Mission, number: Option<u32>) -> Result<u32, Refusal> {
        if let Some(number) = number {
            return found(mission, number).map(|_| number);
        }
        let own = self.own_block().await?.map(|own| own.block);
        if own.is_none() {
            return Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                "this is typed in no block, so say which task you mean",
                "`phux mission` lists them; `show N` or `-t N` names one",
                EXIT_USAGE,
            ));
        }
        let mut mine = mission
            .tasks
            .iter()
            .filter(|(_, task)| task.is_open() && task.block == own);
        match (mine.next(), mine.next()) {
            (Some((number, _)), None) => Ok(*number),
            (None, _) => Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                "no open task is done by this block, so say which you mean",
                "`show N` or `-t N` names one; `phux mission take N` gives it to this block",
                EXIT_USAGE,
            )),
            (Some((one, _)), Some((other, _))) => Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                format!("this block does the tasks {one} and {other}, and maybe more"),
                "`show N` or `-t N` names one",
                EXIT_USAGE,
            )),
        }
    }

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

    /// What killing a session takes with it besides its blocks: its open
    /// tasks, by number and title.
    pub(super) async fn open_tasks(
        &mut self,
        session: phux_core::SessionKey,
    ) -> Result<Vec<String>, Refusal> {
        let at = same(&session).map_err(LinkError::from)?;
        let mission = self.mission_at(at, "").await?;
        let tasks = mission.into_iter().flat_map(|mission| mission.tasks);
        let open = tasks.filter(|(_, task)| task.is_open());
        Ok(open
            .map(|(number, task)| format!("{number} {}", quoted(&task.title)))
            .collect())
    }
}

/// Nobody named the session, so what runs there is not to change.
async fn is_free_for(
    two: &mut Two,
    session: wire::SessionKey,
    name: &str,
    goal: &str,
) -> Result<(), Refusal> {
    let Some(mission) = two.mission_at(session, name).await? else {
        return Ok(());
    };
    let open = mission.tasks.iter().filter(|(_, task)| task.is_open());
    // One that this phux can't read may be open.
    let open = open.count() + mission.unread.len();
    if open == 0 && mission.goal == goal {
        return Ok(());
    }
    let message = format!(
        "the session {} has the mission {} already, with {open} open {}",
        quoted(name),
        quoted(&mission.goal),
        if open == 1 { "task" } else { "tasks" },
    );
    let session = phux_core::escape_command(&[name.to_owned()]);
    let remedy =
        format!("`phux mission new GOAL -s {session}` changes its goal and keeps the tasks");
    let code = codes::AMBIGUOUS_TARGET;
    Err(Refusal::new(code, message, remedy, EXIT_USAGE))
}

/// The only session of this computer, if it is free for this goal.
async fn only_session(two: &mut Two, goal: &str) -> Result<wire::SessionKey, Refusal> {
    let host = two.host().await?;
    let here = host.sessions.iter().filter(|line| line.host == host.host);
    // The intake is there before anyone made a session.
    let made = here.filter(|line| line.session.key != host.intake);
    let all: Vec<_> = made.map(|line| &line.session).collect();
    let (message, remedy) = match all.as_slice() {
        [only] => {
            is_free_for(two, only.key, &only.name, goal).await?;
            return Ok(only.key);
        }
        [] => (
            "there is no session to give a goal to".to_owned(),
            "`phux new NAME` makes one",
        ),
        _ => {
            let names: Vec<_> = all.iter().map(|one| quoted(&one.name)).collect();
            let names = names.join(", ");
            let message = format!("there are several sessions: {names}");
            (message, "say which one gets the goal with `-s SESSION`")
        }
    };
    let code = codes::AMBIGUOUS_TARGET;
    Err(Refusal::new(code, message, remedy, EXIT_USAGE))
}

async fn new(mut two: Two, named: Option<&str>, goal: &str) -> Done {
    let goal = one_line("the goal", goal)?;
    let session = match (named, two.own_block().await?) {
        (Some(name), _) => two.known_session(name).await?.session.key,
        (None, Some(own)) => own.session,
        (None, None) => only_session(&mut two, goal).await?,
    };
    // Its tasks would go with its last block.
    let key = same(&session).map_err(LinkError::from)?;
    two.done(&Request::set_lifetime(key, SessionLifetime::Persistent))
        .await?;
    two.set_goal(session, goal).await?;
    if two.json {
        return show(&mut two, Some(session)).await;
    }
    outln!("goal: {goal}. Next: `phux mission add TITLE -m BRIEF`.");
    Ok(ExitCode::SUCCESS)
}

async fn add(mut two: Two, mission: &Mission, title: String, brief: Option<String>) -> Done {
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
    let number = two.add_task(mission, &task).await?;
    if two.json {
        let mission = two.mission_at(mission.at, &mission.session).await?;
        let mission = mission.ok_or_else(|| no_task(number))?;
        return two.tell(mission, number, "").await;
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

async fn take(mut two: Two, mission: Mission, number: u32, block: Option<&str>) -> Done {
    let block = two.block_to_change(block).await?;
    let change = |task: &mut Task| {
        is_to_do(number, task)?;
        task.is_done_by(Some(block.block));
        Ok(())
    };
    two.change_task(mission.at, number, change).await?;
    let what = format!("done by @{}", block.alias.0);
    two.tell(mission, number, &what).await
}

/// `done 2 -- true` would run a program called `2`.
fn is_no_number(check: &[String]) -> Result<(), Refusal> {
    let Some(number) = check.first().filter(|word| word.parse::<u32>().is_ok()) else {
        return Ok(());
    };
    let message = format!("`{number}` is no command: what follows `done` is the check");
    let remedy = format!(
        "`phux mission done -t {number} -- CHECK` names the task; without `-t` it is the one \
         that this block does"
    );
    let code = codes::USAGE_ERROR;
    Err(Refusal::new(code, message, remedy, EXIT_USAGE))
}

async fn finish(
    mut two: Two,
    mission: Mission,
    number: u32,
    note: Option<String>,
    check: &[String],
) -> Done {
    if let Some(note) = &note {
        one_line("the note", note)?;
    }
    is_to_do(number, found(&mission, number)?)?;
    let by = two.own_at().await?;
    let mut proof = None;
    if !check.is_empty() {
        let command = phux_core::escape_command(check);
        let ran = proof::check(check, two.json);
        // It may have taken an hour, and the server may be another one.
        two.again().await?;
        let failed = match ran {
            Ok((status, passed)) if status.success() => {
                proof = Some(passed);
                None
            }
            Ok((status, _)) => Some(format!("the check failed: {command}: {status}")),
            Err(why) => Some(format!("the check could not run: {command}: {why}")),
        };
        if let Some(failed) = failed {
            let change = |task: &mut Task| {
                task.say(by.clone(), &failed);
                Ok(())
            };
            two.change_task(mission.at, number, change).await?;
            let remedy = format!("task {number} stays open");
            let code = codes::MISSION_CHECK_FAILED;
            return Err(Refusal::new(code, failed, remedy, EXIT_FAILURE));
        }
    }
    let person = by.is_none().then(|| two.person()).flatten();
    let (name, principal) = person.map(|one| (one.name, one.principal)).unzip();
    let done = Finished {
        at: now_unix_ms(),
        note,
        by: by.or(name),
        principal,
        proof,
    };
    let change = |task: &mut Task| task.finish(number, done.clone());
    two.change_task(mission.at, number, change).await?;
    two.tell(mission, number, &format!("done, {}", done.words()))
        .await
}

/// The mission that is meant, or all of them when none is.
async fn show_all(mut two: Two, named: Option<&str>, watch: bool) -> Done {
    let only = match two.mission(named).await {
        Ok(mission) => Some(mission.at),
        Err(why) if named.is_none() && why.err.code == codes::AMBIGUOUS_TARGET => None,
        Err(why) => return Err(why),
    };
    if watch {
        return watch::follow(two, only).await;
    }
    show(&mut two, only).await
}

async fn boards(two: &mut Two, only: Option<wire::SessionKey>) -> Result<Vec<Board>, Refusal> {
    let mut boards = Vec::new();
    for mission in two.missions().await? {
        if only.is_none_or(|only| only == mission.at) {
            boards.push(two.board(mission).await?);
        }
    }
    Ok(boards)
}

fn document(boards: &[Board]) -> Value {
    let missions: Vec<_> = boards.iter().map(Board::json).collect();
    json!({ "schema_version": SCHEMA_VERSION, "missions": missions })
}

fn text(boards: &[Board]) -> Vec<String> {
    let colour = crate::output::color_enabled(std::io::stdout().is_terminal());
    let boards: Vec<_> = boards.iter().map(|board| board.lines(colour)).collect();
    boards.join(&String::new())
}

async fn show(two: &mut Two, only: Option<wire::SessionKey>) -> Done {
    let boards = boards(two, only).await?;
    if two.json {
        return Ok(crate::output::json(&document(&boards)));
    }
    for line in text(&boards) {
        outln!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

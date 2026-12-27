//! `phux mission`: a session with a goal, and who does what for it.
//!
//! The tasks are values of the session. What a task's block does is read from
//! the block each time and never written down, so there is nothing that could
//! be wrong about it after a restart. Any kind of block can do a task.

mod board;
mod import;
mod proof;
mod record;

use std::io::{IsTerminal as _, Read as _, Write as _};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::SessionLifetime;
use phux_core::block::PlaceAt;
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::now_unix_ms;
use serde_json::{Value, json};
use uuid::Uuid;

use self::board::Board;
use self::record::{Finished, Mission, Starting, Task, no_task};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, open};
use crate::commands::launch::{self, Ready};
use crate::commands::{LaunchArgs, MissionAction, MissionArgs, SpawnSplit};
use crate::output::quoted;

const NOT_FOUND: ErrorCode = ErrorCode::NotFound;
const SCHEMA_VERSION: u8 = 2;
/// A start that has not said which block it made is taken for lost after this.
const STARTS_WITHIN_MS: u64 = 30_000;
/// Ages on the board, and blocks of other sessions, are looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Many changes at once are one new board.
const SETTLE: Duration = Duration::from_millis(100);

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
        MissionAction::Show { task } => {
            let board = two.board(mission).await?;
            let found = found(board.mission(), task)?;
            if two.json {
                return Ok(told(&board.task_json(task, found)));
            }
            for line in board.task_lines(task, found) {
                outln!("{line}");
            }
            Ok(ExitCode::SUCCESS)
        }
        MissionAction::Start {
            task,
            integration,
            cwd,
            extra,
        } => {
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
            start(two, mission, task, launch).await
        }
        MissionAction::Take { task, block } => take(two, mission, task, block.as_deref()).await,
        MissionAction::Say { text, task } => {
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
                task.dropped = None;
                // What was proved once stays to be read.
                if let Some(done) = task.done.take() {
                    task.say(
                        by.clone(),
                        format!("opened again; was done: {}", done.words()),
                    );
                }
                Ok(())
            };
            two.change_task(mission.at, task, change).await?;
            two.tell(mission, task, "open").await
        }
    }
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
                "`phux mission new GOAL` gives this session a goal",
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
        let mut mine = mission
            .tasks
            .iter()
            .filter(|(_, task)| task.is_open() && task.block.is_some() && task.block == own);
        match (mine.next(), mine.next()) {
            (Some((number, _)), None) => Ok(*number),
            (None, _) => Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                "no open task is done by this block, so say which you mean",
                "pass `-t N`, or take one with `phux mission take N`",
                EXIT_USAGE,
            )),
            (Some((one, _)), Some((other, _))) => Err(Refusal::new(
                codes::AMBIGUOUS_TARGET,
                format!("this block does the tasks {one} and {other}, and maybe more"),
                "pass `-t N`",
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

async fn new(mut two: Two, named: Option<&str>, goal: &str) -> Done {
    let goal = one_line("the goal", goal)?;
    let session = match (named, two.own_block().await?) {
        (Some(name), _) => two.known_session(name).await?.session.key,
        (None, Some(own)) => own.session,
        (None, None) => {
            let message = "this is typed in no session, so say which one gets the goal";
            let remedy = "`phux new NAME` makes a session; then pass `-s NAME`";
            let code = codes::AMBIGUOUS_TARGET;
            return Err(Refusal::new(code, message, remedy, EXIT_USAGE));
        }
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
    if !text.is_empty() && !text.contains(char::is_control) {
        return Ok(text);
    }
    let message = format!("{what} is one line of text");
    let remedy = "what is longer goes into the brief of a task: `phux mission add TITLE -m BRIEF`";
    Err(Refusal::new(
        codes::USAGE_ERROR,
        message,
        remedy,
        EXIT_USAGE,
    ))
}

/// Refuse a task that nobody can begin.
fn is_to_do(number: u32, task: &Task) -> Result<(), Refusal> {
    if task.is_open() {
        return Ok(());
    }
    let was = if task.done.is_some() {
        "done"
    } else {
        "dropped"
    };
    let message = format!("task {number} is {was}");
    let remedy = format!("`phux mission reopen {number}` opens it again");
    let code = codes::MISSION_NOT_STARTABLE;
    Err(Refusal::new(code, message, remedy, EXIT_FAILURE))
}

async fn take(mut two: Two, mission: Mission, number: u32, block: Option<&str>) -> Done {
    let block = two.block_to_change(block).await?;
    let change = |task: &mut Task| {
        is_to_do(number, task)?;
        task.block = Some(block.block);
        task.starting = None;
        Ok(())
    };
    two.change_task(mission.at, number, change).await?;
    let what = format!("done by @{}", block.alias.0);
    two.tell(mission, number, &what).await
}

/// What the agent is told. The brief is not in it: the agent reads that with
/// phux, so it is on no command line and no shell sees it.
fn first_words(number: u32, session: &str) -> String {
    let session = phux_core::escape_command(&[session.to_owned()]);
    format!(
        "You do task {number} of a phux mission. Read it with `phux mission show {number} -s \
         {session}`. While you work, say in one line how it goes with `phux mission say TEXT`. \
         When it is finished, run `phux mission done -- CHECK` with the command that proves it."
    )
}

async fn start(mut two: Two, mission: Mission, number: u32, mut launch: LaunchArgs) -> Done {
    let title = found(&mission, number)?.title.clone();
    let doer = two.board(mission.clone()).await?.who_is_at(number);
    launch.extra.push(first_words(number, &mission.session));
    let ready = match launch::prepare(launch) {
        Ready::Done(code) => return Ok(code),
        Ready::Native => return Err(super::not_yet("`--acp`", "")),
        Ready::Terminal(ready) => ready,
    };
    let restore = ready.restore().map_err(|why| {
        let message = format!("could not encode agent session provenance: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    let cwd = Some(ready.cwd().to_path_buf());
    let opening = open::opening(ready.argv().to_vec(), cwd, ready.env(), restore)?;

    let mine = Starting {
        operation: wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes()),
        at: now_unix_ms(),
    };
    let lost = found(&mission, number)?.starting;
    // One that was asked for, and whose answer never came.
    let before = match lost {
        Some(lost) => two.done_before(Some(lost.operation)).await?,
        None => None,
    };
    let change = |task: &mut Task| {
        is_to_do(number, task)?;
        is_free(number, task, doer.as_deref(), lost)?;
        task.starting = Some(mine);
        Ok(())
    };
    two.change_task(mission.at, number, change).await?;
    let applied = if let Some(before) = before.filter(|done| !done.blocks.is_empty()) {
        before
    } else {
        let at = PlaceAt::NewTab {
            session: same(&mission.at).map_err(LinkError::from)?,
            index: None,
            name: Some(title),
        };
        let request = Request::open(&opening, at, None);
        match two.make(Some(mine.operation), &request).await {
            Ok(applied) => applied,
            Err(why) => {
                let why = Refusal::from(why);
                if !super::refusals::is_unknown(&why) {
                    let change = |task: &mut Task| {
                        task.starting = task.starting.filter(|one| *one != mine);
                        Ok(())
                    };
                    two.change_task(mission.at, number, change).await?;
                }
                return Err(why);
            }
        }
    };
    let block = applied.blocks.first().map(|made| made.block);
    let change = |task: &mut Task| {
        if task.starting == Some(mine) {
            task.starting = None;
            task.block = block;
        }
        Ok(())
    };
    two.change_task(mission.at, number, change).await?;
    // Says so when its program did not start.
    let made = two.made(&applied).await?;
    let at = made.terminal_id.map_or_default(|id| format!(" in @{id}"));
    two.tell(mission, number, &format!("started{at}")).await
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
    let done = Finished {
        at: now_unix_ms(),
        note,
        proof,
    };
    let change = |task: &mut Task| {
        is_to_do(number, task)?;
        task.done = Some(done.clone());
        Ok(())
    };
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
        return follow(two, only).await;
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
    let boards: Vec<_> = boards.iter().map(Board::lines).collect();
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

/// Show it again whenever it is another. A server that is replaced meanwhile
/// is asked again.
async fn follow(mut two: Two, only: Option<wire::SessionKey>) -> Done {
    let is_screen = !two.json && std::io::stdout().is_terminal();
    let mut last = String::new();
    loop {
        let boards = match boards(&mut two, only).await {
            Err(why) if why.err.code == codes::SERVER_DISCONNECTED => {
                two.link = two.next_server().await.ok_or(why)?;
                continue;
            }
            boards => boards?,
        };
        let now = if two.json {
            document(&boards).to_string()
        } else {
            text(&boards).join("\n")
        };
        if now != last {
            draw(&now, is_screen);
            last = now;
        }
        if only.is_some() && boards.is_empty() {
            let message = "the mission has gone with its session";
            return Err(Refusal::new(codes::STREAM_ENDED, message, "", EXIT_FAILURE));
        }
        let news = async {
            // What is lost is found out when the board is read again.
            let _ = two.link.next().await;
            tokio::time::sleep(SETTLE).await;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(ExitCode::SUCCESS),
            () = tokio::time::sleep(LOOK_AGAIN) => {}
            () = news => {}
        }
    }
}

/// On a screen each board takes the place of the last one.
fn draw(board: &str, is_screen: bool) {
    if !is_screen {
        outln!("{board}");
        return;
    }
    let mut out = String::from("\x1b[H");
    for line in board.lines() {
        out.push_str(line);
        out.push_str("\x1b[K\r\n");
    }
    out.push_str("\x1b[J");
    out!("{out}");
    let _ = std::io::stdout().flush();
}

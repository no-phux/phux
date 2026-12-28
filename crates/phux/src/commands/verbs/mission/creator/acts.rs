//! What the buttons of a board do, and for whom.

use std::fmt::Display;
use std::process::Stdio;
use std::time::Duration;

use phux_client::blocks::{LinkError, same};
use phux_core::block::{Attribution, Party};
use phux_protocol::v2 as wire;
use phux_resource::creator::{Call, CallFailed, Refused};
use phux_resource::now_unix_ms;
use serde_json::Value;

use super::super::super::{EXIT_FAILURE, Refusal, Server, aim, codes};
use super::super::person;
use super::super::record::{Finished, Mission, Person, Task};
use super::super::steps::is_to_do;
use super::{AUTO, AUTO_ADD, AUTO_OFF, BRIEF, DONE, Room, START, TAKE};

/// Who pressed.
enum Who {
    /// A program, in this block that is called so.
    Block(wire::BlockRef, String),
    Person(Person),
}

/// In the words of a command that was refused.
fn refused(why: &Refusal) -> CallFailed {
    let why = why.err.message.clone();
    CallFailed::Refused { why }
}

/// Which task is meant. A button says every value as a text.
pub(super) fn task(call: &Call) -> Result<u32, Refused> {
    let args: Value = serde_json::from_slice(&call.args.bytes).unwrap_or_default();
    let task = &args["task"];
    let number = task.as_u64().and_then(|number| u32::try_from(number).ok());
    let number = number.or_else(|| task.as_str()?.parse().ok());
    number.ok_or_else(|| Refused::new("say which task: {\"task\": \"3\"}"))
}

/// Why a command of phux failed, its code first. It is the last that it said on
/// stderr.
fn why_not(stderr: &[u8]) -> Failed {
    let said = String::from_utf8_lossy(stderr);
    let last = said.lines().rev().find(|line| !line.trim().is_empty());
    let last: Value = serde_json::from_str(last.unwrap_or_default()).unwrap_or_default();
    let of = |name: &str| last["error"][name].as_str().map(ToOwned::to_owned);
    let why = of("message").unwrap_or_else(|| "the agent did not start".to_owned());
    (of("code").unwrap_or_default(), why)
}

/// The code of a refusal, if there is one, and its words.
type Failed = (String, String);

/// A start that takes longer has failed.
const STARTS_WITHIN: Duration = Duration::from_secs(60);

impl Room {
    async fn who(&self, server: &mut Server, from: &Attribution) -> Result<Who, Refusal> {
        match from.party.known() {
            Some(Party::Principal(principal)) => {
                let label = from.label.as_deref();
                let person = person::called(principal.clone(), label, &self.owner);
                return Ok(Who::Person(person));
            }
            Some(Party::Block(block)) => {
                let block: wire::BlockKey = same(&block.block).map_err(LinkError::from)?;
                let target = aim::read(&format!("^{block}"))?;
                // One on another computer is not known here.
                let found = server.link.resolve(&target).await.unwrap_or_default();
                if let Some(found) = found.into_iter().next() {
                    return Ok(Who::Block(found.block, format!("@{}", found.alias.0)));
                }
            }
            _ => {}
        }
        let message = "phux can't tell here who pressed this";
        let remedy = "use `phux mission` on the computer of this board";
        let code = codes::PERMISSION_DENIED;
        Err(Refusal::new(code, message, remedy, EXIT_FAILURE))
    }

    pub(super) async fn act(&self, call: &Call) -> Result<(), CallFailed> {
        let mut server = self.reach().await.map_err(|why| refused(&why))?;
        let mission = self
            .mission(&mut server)
            .await
            .map_err(|why| refused(&why))?;
        let mission = mission.ok_or_else(|| Refused::new("this session has no mission"))?;
        match call.method.as_str() {
            AUTO_OFF => {
                return Ok(self.turn_off()?);
            }
            BRIEF => {
                self.turn_page(task(call)?);
                return Ok(());
            }
            AUTO | AUTO_ADD => {
                let board = server.board(mission).await.map_err(|why| refused(&why))?;
                return self.switch(call, &board.look());
            }
            _ => {}
        }
        let number = task(call)?;
        if call.method.as_str() == START {
            self.with()?;
            let started = self.run_start(&mission, number, None).await;
            return started.map_err(|(_, why)| CallFailed::Failed { why });
        }
        let who = self.who(&mut server, &call.from).await;
        let who = who.map_err(|why| refused(&why))?;
        let (name, principal) = match &who {
            Who::Block(_, at) => (at.clone(), None),
            Who::Person(person) => (person.name.clone(), Some(person.principal.clone())),
        };
        let change = |task: &mut Task| match call.method.as_str() {
            TAKE => {
                is_to_do(number, task)?;
                match &who {
                    Who::Block(block, _) => task.is_done_by(Some(*block)),
                    Who::Person(person) => task.is_taken_by(person.clone()),
                }
                Ok(())
            }
            DONE => {
                let done = Finished {
                    at: now_unix_ms(),
                    note: None,
                    by: Some(name.clone()),
                    principal: principal.clone(),
                    proof: None,
                };
                task.finish(number, done)
            }
            _ => {
                task.reopen(Some(name.clone()));
                Ok(())
            }
        };
        let changed = server.change_task(mission.at, number, change).await;
        changed.map(drop).map_err(|why| refused(&why))
    }

    /// The integration that this board starts.
    pub(super) fn with(&self) -> Result<&str, Refused> {
        let why = "this board was opened without an integration to start";
        let with = self.options.with.as_deref();
        with.ok_or_else(|| Refused::new(why))
    }

    /// As it is typed, or only as the owner has `seen` it. That is a program of its own, for it reads settings and
    /// looks for programs, and nothing may wait in the server for that.
    pub(super) async fn run_start(
        &self,
        mission: &Mission,
        number: u32,
        seen: Option<&str>,
    ) -> Result<(), Failed> {
        let failed = |why: &dyn Display| (String::new(), why.to_string());
        let program = phux_config::instance::running_executable();
        let mut run = tokio::process::Command::new(program.map_err(|why| failed(&why))?);
        run.env("PHUX_SOCKET", &self.socket).args([
            "mission",
            START,
            &number.to_string(),
            "--json",
        ]);
        if let Some(seen) = seen {
            // Who may write tasks may choose the session's name, too.
            run.arg(format!("--session=^{}", mission.at));
            run.arg(format!("--seen={seen}"));
        } else {
            run.arg(format!("--session={}", mission.session));
        }
        if let Some(folder) = &self.options.folder {
            run.arg("--cwd").arg(folder);
        }
        run.args(&self.options.with).stdin(Stdio::null());
        let ran = tokio::time::timeout(STARTS_WITHIN, run.output()).await;
        let ran = ran.map_err(|_| failed(&"it took longer than a minute"))?;
        let ran = ran.map_err(|why| failed(&why))?;
        if ran.status.success() {
            return Ok(());
        }
        Err(why_not(&ran.stderr))
    }
}

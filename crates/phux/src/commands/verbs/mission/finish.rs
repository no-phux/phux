//! `phux mission done`: a task is done, with what proves it.

use phux_resource::now_unix_ms;

use super::super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use super::meant::found;
use super::record::{Finished, Mission, Task};
use super::steps::is_to_do;
use super::{one_line, proof};

/// `done 2 -- true` would run a program called `2`.
pub(super) fn is_no_number(check: &[String]) -> Result<(), Refusal> {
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

pub(super) async fn finish(
    mut server: Server,
    mission: Mission,
    number: u32,
    note: Option<String>,
    check: &[String],
) -> Done {
    if let Some(note) = &note {
        one_line("the note", note)?;
    }
    is_to_do(number, found(&mission, number)?)?;
    let by = server.own_at().await?;
    let mut proof = None;
    if !check.is_empty() {
        let command = phux_core::escape_command(check);
        let ran = proof::check(check, server.json);
        // It may have taken an hour, and the server may be another one.
        server.again().await?;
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
            server.change_task(mission.at, number, change).await?;
            let remedy = format!("task {number} stays open");
            let code = codes::MISSION_CHECK_FAILED;
            return Err(Refusal::new(code, failed, remedy, EXIT_FAILURE));
        }
    }
    let person = by.is_none().then(|| server.person()).flatten();
    let (name, principal) = person.map(|one| (one.name, one.principal)).unzip();
    let done = Finished {
        at: now_unix_ms(),
        note,
        by: by.or(name),
        principal,
        proof,
    };
    let change = |task: &mut Task| task.finish(number, done.clone());
    server.change_task(mission.at, number, change).await?;
    server
        .tell(mission, number, &format!("done, {}", done.words()))
        .await
}

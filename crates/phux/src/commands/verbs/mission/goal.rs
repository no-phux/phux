//! `phux mission new`: a session gets a goal.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::SessionLifetime;
use phux_protocol::v2 as wire;

use super::super::{Done, EXIT_USAGE, Refusal, Server, codes};
use super::one_line;
use super::show::show;
use crate::output::quoted;

/// Nobody named the session, so what runs there is not to change.
async fn is_free_for(
    server: &mut Server,
    session: wire::SessionKey,
    name: &str,
    goal: &str,
) -> Result<(), Refusal> {
    let Some(mission) = server.mission_at(session, name).await? else {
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
async fn only_session(server: &mut Server, goal: &str) -> Result<wire::SessionKey, Refusal> {
    let host = server.host().await?;
    let here = host.sessions.iter().filter(|line| line.host == host.host);
    // The intake is there before anyone made a session.
    let made = here.filter(|line| line.session.key != host.intake);
    let all: Vec<_> = made.map(|line| &line.session).collect();
    let (message, remedy) = match all.as_slice() {
        [only] => {
            is_free_for(server, only.key, &only.name, goal).await?;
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

pub(super) async fn new(mut server: Server, named: Option<&str>, goal: &str) -> Done {
    let goal = one_line("the goal", goal)?;
    let session = match (named, server.own_block().await?) {
        (Some(name), _) => server.known_session(name).await?.session.key,
        (None, Some(own)) => own.session,
        (None, None) => only_session(&mut server, goal).await?,
    };
    // Its tasks would go with its last block.
    let key = same(&session).map_err(LinkError::from)?;
    server
        .done(&Request::set_lifetime(key, SessionLifetime::Persistent))
        .await?;
    server.set_goal(session, goal).await?;
    if server.json {
        return show(&mut server, Some(session)).await;
    }
    outln!("goal: {goal}. Next: `phux mission add TITLE -m BRIEF`.");
    Ok(ExitCode::SUCCESS)
}

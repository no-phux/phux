//! `phux agent session open|close`: an agent's session, which is a block of the
//! creator [`phux.agent`](CREATOR) that is bound to the one the agent runs in.

use std::process::ExitCode;

use phux_client::agent::document::{AgentSessionCloseDocument, AgentSessionOpenDocument, V1};
use phux_client::agent_session::AgentSessionError;
use phux_client::blocks::{LinkError, same};
use phux_client::resource::TERMINAL;
use phux_client_core::blocks::{LeftWhy, Opening, Request};
use phux_core::block::{
    BlockKey, CloseTarget, FlavorRef, Opaque, Open as Known, Outcome, PlaceAt, RunState, Why,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::v2::agent::{About, CREATOR, OPTIONS, SESSION};

use super::agent_log::{detail_of, first_in, gone, id_of, no, watched, wrong_kind};
use super::refusals::not_yet_here;
use super::{Done, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::agent::resource_session::SessionAction;
use crate::commands::attach::far::address;

pub(super) async fn session(mut server: Server, action: SessionAction) -> Done {
    match action {
        SessionAction::Open {
            target,
            provider,
            native_id,
            fresh,
            json,
        } => {
            server.json |= json;
            let fresh = fresh.as_deref().map(serde_json::from_str).transpose();
            let about = About {
                provider,
                native_id,
                fresh: fresh.map_err(|why| not_fresh(&why))?,
                pid: agent_pid(),
            };
            open(server, &target, about).await
        }
        SessionAction::Close { target, json } => {
            server.json |= json;
            close(server, &target).await
        }
    }
}

/// The process of the agent, as its hook says. In the environment and not a
/// flag, so that a hook can say it to every phux.
fn agent_pid() -> Option<i32> {
    let pid = std::env::var("PHUX_AGENT_PID").ok()?;
    pid.parse().ok().filter(|pid| *pid > 1)
}

fn not_fresh(why: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        codes::RECORD_INVALID,
        format!("--fresh can't be taken: {why}"),
        "`phux agent session open --help` shows what it looks like",
        EXIT_USAGE,
    )
}

/// A session to open for the agent in `host`.
fn opening(host: BlockKey, about: &About) -> Result<Opening, LinkError> {
    let broken = |why: String| LinkError::Nonsense(why);
    let made_by = FlavorRef {
        creator: CREATOR.parse().map_err(|_| broken(CREATOR.to_owned()))?,
        flavor: SESSION.parse().map_err(|_| broken(SESSION.to_owned()))?,
        from: None,
        base: None,
    };
    let options = serde_json::to_vec(about).map_err(|why| broken(why.to_string()))?;
    let options = Opaque {
        format: OPTIONS.into(),
        bytes: options.into(),
    };
    let mut opening = Opening::new(made_by, options);
    opening.block.bound_to = Some(host);
    Ok(opening)
}

async fn open(mut server: Server, target: &str, about: About) -> Done {
    if about.provider.trim().is_empty() {
        return Err(Refusal::new(
            codes::RECORD_INVALID,
            "--provider must not be empty",
            "name the harness, e.g. `--provider claude`",
            EXIT_USAGE,
        ));
    }
    about.check().map_err(not_fresh)?;
    let found = server.block(target).await?;
    let (key, session) = watched(&mut server, &found).await?;
    let host = server.view()?.block(key).ok_or_else(gone)?;
    let parent = id_of(host);
    if !host.facts.can_be_bound_to {
        let why = wrong_kind(host, TERMINAL);
        return Ok(no(&server, "agent session open", &why));
    }
    let at = PlaceAt::Detached {
        session,
        why: Why::NoView,
    };
    let open = Request::open(&opening(key, &about)?, at, None);
    let applied = server.link.done(&open).await?;
    let made = applied.blocks.first().ok_or_else(gone)?;
    let resource = address(&ResourceId::local(made.alias.0));
    let session = same(&made.block.block).map_err(LinkError::from)?;
    if let Some(stage) = server.not_started(session).await? {
        // What never was is not to stand there. It may be gone already.
        let close = Request::close(CloseTarget::Block(session), 0);
        drop(server.link.done(&close).await);
        let why = AgentSessionError::Refused(format!("the session did not start: {stage}"));
        return Ok(no(&server, "agent session open", &why));
    }
    if about.fresh.is_some() && !server.knows_fresh(session).await? {
        // To that server it is one of which nobody knows the conversation.
        let close = Request::close(CloseTarget::Block(session), 0);
        server.link.done(&close).await?;
        return Err(not_yet_here("`--fresh`"));
    }
    let first = first_in(server.view()?, key, None);
    server
        .talks(key, first.as_ref().unwrap_or(&about), false)
        .await?;
    if !server.json {
        outln!("{resource}");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&AgentSessionOpenDocument {
        schema_version: V1,
        resource,
        parent: address(&parent),
        provider: about.provider,
        native_id: about.native_id,
    }))
}

async fn close(mut server: Server, target: &str) -> Done {
    let session = match server.agent_session(target).await? {
        Ok(session) => session,
        Err(why) => return Ok(no(&server, "agent session close", &why)),
    };
    let view = server.view()?;
    let about = detail_of(view, session.key).map(|detail| detail.about);
    let host = session.host.as_ref().map(|(host, _)| *host);
    let next = host.and_then(|host| first_in(view, host, Some(session.key)));
    let close = Request::close(CloseTarget::Block(session.key), 0);
    server.link.done(&close).await?;
    let is_last = next.is_none();
    if let Some((host, about)) = host.zip(next.or(about)) {
        server.talks(host, &about, is_last).await?;
    }
    let resource = address(&session.at);
    if !server.json {
        outln!("{resource}\tclosed");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&AgentSessionCloseDocument {
        schema_version: V1,
        resource,
        closed: true,
    }))
}

fn why_over(outcome: Option<&Known<Outcome>>) -> String {
    match outcome.and_then(Known::known) {
        Some(Outcome::NotStarted { stage, .. }) => stage.clone(),
        _ => "it has just ended".to_owned(),
    }
}

impl Server {
    /// Wait until a session was started, and say how far it got when it was not.
    async fn not_started(&mut self, session: BlockKey) -> Result<Option<String>, Refusal> {
        loop {
            let view = self.view()?;
            let run = view.block(session).and_then(|block| block.run.as_deref());
            match run.map(|run| run.state) {
                Some(RunState::Starting) | None => {}
                Some(RunState::Failed | RunState::Ended) => {
                    return Ok(Some(why_over(run.and_then(|run| run.outcome.as_ref()))));
                }
                Some(RunState::Running | RunState::Stopping | RunState::Lost) => return Ok(None),
            }
            // Before it is heard of, it is in neither.
            if let Some(left) = view.left().iter().find(|left| left.block == session) {
                let Known::Known(LeftWhy::Ended { outcome }) = &left.why else {
                    return Ok(Some("somebody closed it".to_owned()));
                };
                return Ok(Some(why_over(Some(outcome))));
            }
            self.link.next().await?;
        }
    }

    /// Whether the server knows that the conversation of this one is still to
    /// begin. One that is too old skipped that.
    async fn knows_fresh(&mut self, session: BlockKey) -> Result<bool, Refusal> {
        loop {
            let view = self.view()?;
            view.block(session).ok_or_else(gone)?;
            if let Some(detail) = detail_of(view, session) {
                return Ok(detail.about.fresh.is_some());
            }
            self.link.next().await?;
        }
    }
}

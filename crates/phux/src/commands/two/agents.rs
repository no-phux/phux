//! `phux agent list`, `show`, `set` and `clear` on a 2.0 server.
//!
//! What an agent does is the live status of its block, which any creator may
//! report. Its name is the block's own, so `%NAME` finds it.

use std::process::ExitCode;

use phux_client::agent::detect::{
    AgentIdentity, AgentKind, AgentSource, AgentStateReport, agents_document,
};
use phux_client::agent::document::{AgentClearDocument, AgentSetDocument};
use phux_client::agent_meta::AgentRecord;
use phux_client::blocks::{LinkError, same};
use phux_client::contract::codes::{INVALID_AGENT_NAME, SELECTOR_NOT_SINGLE};
use phux_client::selector::is_addressable_agent_name;
use phux_client_core::agent_record::AgentState;
use phux_client_core::blocks::{Activity, Request, SessionView, Status};
use phux_core::block::{Block, BlockKey, Open};
use phux_protocol::v2::Match;

use super::{Done, EXIT_USAGE, Refusal, Two, codes, without};
use crate::commands::agent::action_flags::{ListFlags, SetFlags};

pub(super) async fn list(mut two: Two, flags: &ListFlags) -> Done {
    let mut agents = all(&mut two).await?;
    agents.retain(|(_, is_agent, agent)| {
        let state = agent.state.as_str();
        let fits = flags.state.is_empty() || flags.state.iter().any(|wanted| wanted == state);
        *is_agent
            && fits
            && flags
                .query
                .as_ref()
                .is_none_or(|query| agent.matches_query(query))
    });
    let agents: Vec<_> = agents.into_iter().map(|(_, _, agent)| agent).collect();
    if agents.is_empty() && !two.json {
        outln!("No block says that it is an agent.");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(print(two.json, &agents))
}

pub(super) async fn show(mut two: Two, target: Option<&str>) -> Done {
    let (_, key) = resolve(&mut two, target).await?;
    let agents = all(&mut two).await?.into_iter();
    let agent = agents
        .filter(|(of, ..)| *of == key)
        .map(|(.., agent)| agent);
    Ok(print(two.json, &agent.collect::<Vec<_>>()))
}

/// The name is the block's. What the block does is for its creator to say.
pub(super) async fn set(mut two: Two, target: Option<&str>, flags: &SetFlags) -> Done {
    without(&[
        ("--kind", flags.kind.is_some()),
        ("--state", flags.state.is_some()),
        ("--attention", flags.attention.is_some()),
        ("--session", flags.session.is_some()),
    ])?;
    let name = flags.name.trim().to_owned();
    if name.is_empty() {
        let message = "agent --name must not be empty";
        let hint = "see `phux agent set --help`";
        return Err(Refusal::new(codes::USAGE_ERROR, message, hint, EXIT_USAGE));
    }
    let (at, key) = resolve(&mut two, target).await?;
    let request = Request::rename_block(key, Some(name.clone()));
    two.link.done(&request).await?;
    if two.json {
        let record = AgentRecord {
            name,
            ..AgentRecord::default()
        };
        return Ok(crate::output::json(&AgentSetDocument::new(at, &record)));
    }
    outln!("{at}\t{name}");
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn clear(mut two: Two, target: Option<&str>) -> Done {
    let (at, key) = resolve(&mut two, target).await?;
    two.link.done(&Request::rename_block(key, None)).await?;
    if two.json {
        return Ok(crate::output::json(&AgentClearDocument::new(at)));
    }
    outln!("{at}\t-");
    Ok(ExitCode::SUCCESS)
}

/// The block these words mean, or the one that this runs in.
async fn resolve(two: &mut Two, target: Option<&str>) -> Result<(String, BlockKey), Refusal> {
    let own = match target {
        Some(_) => None,
        None => two.own_block().await?,
    };
    let found: Match = match own {
        Some(own) => own,
        None => two.block_or_shown(target).await?,
    };
    let key = same(&found.block.block).map_err(LinkError::from)?;
    Ok((format!("@{}", found.alias.0), key))
}

/// Every block of this host: its key, whether it says that it is an agent,
/// and what is known of it. In the order of their numbers.
async fn all(two: &mut Two) -> Result<Vec<(BlockKey, bool, AgentStateReport)>, Refusal> {
    let host = two.link.host().await?;
    let mut found = Vec::new();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        two.watch(line).await?;
        let view = two.view()?;
        let one = |block| {
            let status = status_of(view, block);
            let is_agent = block.facts.converses || activity_of(status).is_some();
            (block.alias, block.key, is_agent, read(view, block, status))
        };
        found.extend(view.blocks().map(one));
    }
    found.sort_by_key(|(alias, ..)| *alias);
    let names: Vec<_> = found
        .iter()
        .filter_map(|(.., agent)| agent.address.clone())
        .collect();
    let one = |(_, key, is_agent, mut agent): (_, _, _, AgentStateReport)| {
        let several = |name: &String| names.iter().filter(|other| *other == name).count() > 1;
        if agent.address.as_ref().is_some_and(several) {
            agent.set_address(Some(Err(SELECTOR_NOT_SINGLE)));
        }
        (key, is_agent, agent)
    };
    Ok(found.into_iter().map(one).collect())
}

fn status_of<'a>(view: &'a SessionView, block: &Block) -> Option<&'a Status> {
    view.live_of(block.key)?.status.as_ref()
}

/// What its creator says it does, in the words of 1.x. Nothing when it says
/// nothing that this build knows.
fn activity_of(status: Option<&Status>) -> Option<&'static str> {
    match status?.activity {
        Open::Known(Activity::Idle) => Some("idle"),
        Open::Known(Activity::Working) => Some("working"),
        Open::Known(Activity::NeedsYou) => Some("blocked"),
        Open::Known(Activity::Done) => Some("done"),
        Open::Known(Activity::Unknown) | Open::Unknown(_) => None,
    }
}

fn read(view: &SessionView, block: &Block, status: Option<&Status>) -> AgentStateReport {
    let said = activity_of(status);
    let state = said.and_then(AgentState::from_word).unwrap_or_default();
    let title = status.and_then(|status| status.title.clone());
    let id = block.name.clone().unwrap_or_else(|| "unknown".to_owned());
    let label = title.clone().unwrap_or_else(|| id.clone());
    let is_agent = said.is_some() || block.facts.converses;
    let source = |word: &str| AgentSource::new("status", "what its creator says", 1.0, word);
    let mut agent = AgentStateReport {
        terminal: block.alias.to_string(),
        session: view.session().name.clone(),
        window: "-".to_owned(),
        agent: AgentIdentity {
            id,
            label,
            kind: if is_agent {
                AgentKind::DECLARED
            } else {
                AgentKind::UNKNOWN
            },
        },
        state,
        confidence: if said.is_some() { 1.0 } else { 0.0 },
        attention: state.default_attention(),
        title,
        cwd: status.and_then(|status| status.directory.clone()),
        sources: said.map(source).into_iter().collect(),
        explanation: said.map_or_else(
            || "nobody has said what it does".to_owned(),
            |word| format!("its creator says {word}"),
        ),
        agent_session: None,
        address: None,
        address_refusal: None,
    };
    let address = |name: &String| {
        if is_addressable_agent_name(name) {
            Ok(format!("%{name}"))
        } else {
            Err(INVALID_AGENT_NAME)
        }
    };
    agent.set_address(block.name.as_ref().map(address));
    agent
}

fn print(json: bool, agents: &[AgentStateReport]) -> ExitCode {
    if json {
        return crate::output::json(&agents_document(agents));
    }
    for agent in agents {
        outln!(
            "{}\t{}\t{}\t{}\t{:.2}\t{}",
            agent.terminal,
            agent.agent.id,
            agent.address_column(),
            agent.state,
            agent.confidence,
            agent.explanation
        );
    }
    ExitCode::SUCCESS
}

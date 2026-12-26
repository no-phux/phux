//! `phux agent list`, `show`, `set` and `clear` on a 2.0 server.
//!
//! What an agent does is the live status of its block, which any creator may
//! report. Its name is the block's own, so `%NAME` finds it.

use std::process::ExitCode;

use phux_client::agent::detect::{
    AgentIdentity, AgentKind, AgentSource, AgentStateReport, agents_document,
};
use phux_client::agent::document::{AgentClearDocument, AgentSetDocument};
use phux_client::agent_meta::{AgentAttention, AgentRecord, MAX_AGENT_RECORD_BYTES};
use phux_client::blocks::{LinkError, same};
use phux_client::contract::codes::{INVALID_AGENT_NAME, SELECTOR_NOT_SINGLE};
use phux_client::selector::is_addressable_agent_name;
use phux_client_core::agent_record::AgentState;
use phux_client_core::blocks::{Activity, Request, SessionView, Status};
use phux_core::block::{Alias, Block, BlockKey, Open};
use phux_protocol::v2::Match;
use phux_protocol::v2::terminal::Detail;

use super::agent_log::{is_session, session_in};
use super::declared::Declared;
use super::{Done, EXIT_USAGE, Refusal, Two, codes, without};
use crate::commands::agent::action_flags::{ListFlags, SetFlags};

pub(super) async fn list(mut two: Two, flags: &ListFlags) -> Done {
    let mut agents = all(&mut two).await?;
    agents.retain(|one| {
        let state = one.report.state.as_str();
        let fits = flags.state.is_empty() || flags.state.iter().any(|wanted| wanted == state);
        one.is_agent
            && fits
            && flags
                .query
                .as_ref()
                .is_none_or(|query| one.report.matches_query(query))
    });
    let agents: Vec<_> = agents.into_iter().map(|one| one.report).collect();
    if agents.is_empty() && !two.json {
        outln!("No block says that it is an agent.");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(print(two.json, &agents))
}

pub(super) async fn show(mut two: Two, target: Option<&str>) -> Done {
    let (_, key) = resolve(&mut two, target).await?;
    let agents = all(&mut two).await?.into_iter();
    let agent = agents.filter(|one| one.key == key).map(|one| one.report);
    Ok(print(two.json, &agent.collect::<Vec<_>>()))
}

/// The name is the block's. What the block does is for its creator to say.
pub(super) async fn set(mut two: Two, target: Option<&str>, flags: &SetFlags) -> Done {
    without(&[("--state", flags.state.is_some())])?;
    let name = flags.name.trim().to_owned();
    if name.is_empty() {
        let message = "agent --name must not be empty";
        let hint = "see `phux agent set --help`";
        return Err(Refusal::new(codes::USAGE_ERROR, message, hint, EXIT_USAGE));
    }
    let (at, key) = resolve(&mut two, target).await?;
    let kind = match &flags.kind {
        Some(kind) => Some(kind.clone()),
        None => two.declared(key).await?.and_then(|had| had.kind),
    };
    let declared = Declared {
        kind,
        attention: flags.attention.clone().map(AgentAttention::from),
        session: flags.session.clone(),
    };
    let mut record = AgentRecord {
        name: name.clone(),
        ..AgentRecord::default()
    };
    declared.clone().tell(&mut record);
    let encoded = record.encode().len();
    if encoded > MAX_AGENT_RECORD_BYTES {
        let message = format!(
            "agent record is {encoded} bytes; the limit is {MAX_AGENT_RECORD_BYTES} \
             (shorten --name, --kind or --session)"
        );
        let hint = "see `phux agent set --help`";
        return Err(Refusal::new(codes::USAGE_ERROR, message, hint, EXIT_USAGE));
    }
    let request = Request::rename_block(key, Some(name.clone()));
    two.link.done(&request).await?;
    two.declare(key, Some(&declared)).await?;
    if two.json {
        return Ok(crate::output::json(&AgentSetDocument::new(at, &record)));
    }
    outln!("{at}\t{name}");
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn clear(mut two: Two, target: Option<&str>) -> Done {
    let (at, key) = resolve(&mut two, target).await?;
    two.link.done(&Request::rename_block(key, None)).await?;
    two.declare(key, None).await?;
    if two.json {
        return Ok(crate::output::json(&AgentClearDocument::new(at)));
    }
    outln!("{at}\t-");
    Ok(ExitCode::SUCCESS)
}

/// The block these words mean, or the one that this runs in. The records of
/// its session are read.
pub(super) async fn resolve(
    two: &mut Two,
    target: Option<&str>,
) -> Result<(String, BlockKey), Refusal> {
    let own = match target {
        Some(_) => None,
        None => two.own_block().await?,
    };
    let found: Match = match own {
        Some(own) => own,
        None => two.block_or_shown(target).await?,
    };
    let key = watched(two, &found).await?;
    Ok((format!("@{}", found.alias.0), key))
}

/// The block that was found, once its session is watched.
pub(super) async fn watched(two: &mut Two, found: &Match) -> Result<BlockKey, Refusal> {
    let key = same(&found.block.block).map_err(LinkError::from)?;
    let session = same(&found.session).map_err(LinkError::from)?;
    two.link.watch(session).await?;
    Ok(key)
}

/// A block, and what is known of the agent in it.
pub(super) struct One {
    alias: Alias,
    pub(super) key: BlockKey,
    /// Whether it says that it is one, or somebody did.
    pub(super) is_agent: bool,
    is_named: bool,
    pub(super) record: AgentRecord,
    pub(super) report: AgentStateReport,
}

impl One {
    /// Add what was said of it to what was found out.
    pub(super) fn tell(&mut self, declared: Declared) {
        self.is_agent = true;
        declared.tell(&mut self.record);
        self.report.agent.label.clone_from(&self.record.name);
        if let Some(kind) = &self.record.kind {
            self.report.agent.id.clone_from(kind);
        }
        self.report.agent.kind = AgentKind::DECLARED;
        self.report.attention = self.record.effective_attention();
    }
}

/// Every block of this host, in the order of their numbers.
pub(super) async fn all(two: &mut Two) -> Result<Vec<One>, Refusal> {
    let host = two.host().await?;
    let mut found = Vec::new();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        two.watch(line).await?;
        let mut here = read_all(two.view()?);
        // One that somebody said something of has the name that he gave it.
        for one in here.iter_mut().filter(|one| one.is_named) {
            if let Some(declared) = two.declared(one.key).await? {
                one.tell(declared);
            }
        }
        found.extend(here);
    }
    found.sort_by_key(|one| one.alias);
    let names: Vec<_> = found
        .iter()
        .filter_map(|one| one.report.address.clone())
        .collect();
    for one in &mut found {
        let several = |name: &String| names.iter().filter(|other| *other == name).count() > 1;
        if one.report.address.as_ref().is_some_and(several) {
            one.report.set_address(Some(Err(SELECTOR_NOT_SINGLE)));
        }
    }
    Ok(found)
}

/// Every block of one session.
pub(super) fn read_all(view: &SessionView) -> Vec<One> {
    let one = |block: &Block| {
        let status = status_of(view, block);
        let its = session_in(view, block.key);
        // The block's own word goes first, and not every kind has one.
        let said = activity_of(status).or_else(|| word(its.as_ref()?.1));
        let its = its.map(|(session, _)| session);
        // The program that was found in a terminal, `claude` say.
        let program = status
            .and_then(|status| status.detail.clone())
            .and_then(|detail| serde_json::from_value::<Detail>(detail).ok())
            .and_then(|detail| detail.agent);
        let name = block.name.clone().or_else(|| program.clone());
        let name = name.unwrap_or_else(|| "unknown".to_owned());
        One {
            alias: block.alias,
            key: block.key,
            // An agent's session is told with the block that the agent is in.
            is_agent: !is_session(block)
                && (block.facts.converses || said.is_some() || program.is_some()),
            is_named: block.name.is_some(),
            record: AgentRecord {
                name: name.clone(),
                kind: program,
                state: said.and_then(AgentState::from_word).unwrap_or_default(),
                ..AgentRecord::default()
            },
            report: AgentStateReport {
                agent_session: its,
                ..read(view, block, (status, said), name)
            },
        }
    };
    view.blocks().map(one).collect()
}

fn status_of<'a>(view: &'a SessionView, block: &Block) -> Option<&'a Status> {
    view.live_of(block.key)?.status.as_ref()
}

/// What its creator says it does, in the words of 1.x. Nothing when it says
/// nothing that this build knows.
fn activity_of(status: Option<&Status>) -> Option<&'static str> {
    match status?.activity {
        Open::Known(activity) => word(activity),
        Open::Unknown(_) => None,
    }
}

const fn word(activity: Activity) -> Option<&'static str> {
    match activity {
        Activity::Idle => Some("idle"),
        Activity::Working => Some("working"),
        Activity::NeedsYou => Some("blocked"),
        Activity::Done => Some("done"),
        Activity::Unknown => None,
    }
}

fn read(
    view: &SessionView,
    block: &Block,
    (status, said): (Option<&Status>, Option<&'static str>),
    id: String,
) -> AgentStateReport {
    let state = said.and_then(AgentState::from_word).unwrap_or_default();
    let title = status.and_then(|status| status.title.clone());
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

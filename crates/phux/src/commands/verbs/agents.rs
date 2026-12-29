//! `phux agent list`, `show`, `set` and `clear`.
//!
//! What an agent does is the live status of its block, which any creator may
//! report. Its name is the block's own, so `%NAME` finds it.

use std::path::Path;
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
use phux_core::block::{Alias, Apart, Block, BlockKey, Open};
use phux_protocol::v2::Match;
use phux_protocol::v2::terminal::Detail;

use super::agent_log::{is_session, session_in};
use super::declared::{Declared, speaker};
use super::{Done, EXIT_USAGE, Refusal, Server, codes, without};
use crate::commands::agent::action_flags::{ListFlags, SetFlags};

/// The agents. `--json` has every pane, also with none in it: a script that
/// looks for a pane to drive starts there.
pub(super) async fn list(mut server: Server, flags: &ListFlags) -> Done {
    let mut agents = all(&mut server).await?;
    agents.retain(|one| {
        let state = one.report.state.as_str();
        let fits = flags.state.is_empty() || flags.state.iter().any(|wanted| wanted == state);
        !one.is_session
            && (server.json || one.is_agent)
            && fits
            && flags
                .query
                .as_ref()
                .is_none_or(|query| one.report.matches_query(query))
    });
    let agents: Vec<_> = agents.into_iter().map(|one| one.report).collect();
    if agents.is_empty() && !server.json {
        let is_filtered = !flags.state.is_empty() || flags.query.is_some();
        let none = if is_filtered {
            "No agent is like that."
        } else {
            "No block says that it is an agent."
        };
        outln!("{none}");
    }
    Ok(print(server.json, &agents))
}

pub(super) async fn show(mut server: Server, target: Option<&str>) -> Done {
    let (_, key) = resolve(&mut server, target).await?;
    let agents = all(&mut server).await?.into_iter();
    let agent = agents.filter(|one| one.key == key).map(|one| one.report);
    Ok(print(server.json, &agent.collect::<Vec<_>>()))
}

/// The name is the block's. What the block does is for its creator to say.
pub(super) async fn set(mut server: Server, target: Option<&str>, flags: &SetFlags) -> Done {
    let instead = "`phux agent report-state --help` is for the hook of an agent that runs there";
    without(&[("--state", flags.state.is_some(), instead)])?;
    let name = flags.name.trim().to_owned();
    if name.is_empty() {
        let message = "agent --name must not be empty";
        let hint = "see `phux agent set --help`";
        return Err(Refusal::new(codes::USAGE_ERROR, message, hint, EXIT_USAGE));
    }
    let found = server.block_to_change(target).await?;
    let (at, key) = at_of(&mut server, &found).await?;
    let had = server.said_of(key).await?.unwrap_or_default();
    // An integration says the kind twice: nobody chose this name.
    let is_plain = flags.kind.as_ref().or(had.kind.as_ref());
    let is_plain = is_plain.is_some_and(|kind| kind.eq_ignore_ascii_case(&name));
    // A wrapper may give its agent another name, for as long as it is there.
    let by_an_agent = is_plain || speaker().as_ref() == Some(flags.kind.as_ref().unwrap_or(&name));
    let kept = had.clone().chosen().filter(|_| by_an_agent);
    let name = kept
        .as_ref()
        .and_then(|kept| kept.name.clone())
        .unwrap_or(name);
    let mut declared = Declared {
        name: Some(name.clone()),
        is_chosen: kept.is_some() || !by_an_agent,
        kind: flags.kind.clone().or(had.kind),
        attention: flags
            .attention
            .clone()
            .map(AgentAttention::from)
            .or_else(|| kept.as_ref()?.attention),
        session: flags.session.clone(),
    };
    let mut record = AgentRecord {
        name,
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
    if kept.is_some() {
        // The block has that name.
    } else if is_plain {
        record.name = name_apart(&mut server, key, record.name, had.name).await?;
        declared.name = Some(record.name.clone());
    } else {
        name_block(&mut server, key, Some(&record.name)).await?;
    }
    server.declare(key, Some(&declared)).await?;
    if server.json {
        return Ok(crate::output::json(&AgentSetDocument::new(at, &record)));
    }
    outln!("{at}\t{}", written(&record));
    Ok(ExitCode::SUCCESS)
}

async fn name_block(server: &mut Server, key: BlockKey, name: Option<&str>) -> Result<(), Refusal> {
    let request = Request::rename_block(key, name.map(str::to_owned));
    server.done(&request).await?;
    Ok(())
}

/// Name the block after the `kind` of agent in it. The server adds a number
/// when another has that name: `%claude` would reach neither of two. A name that
/// somebody else gave it stays, and only what is in it is then called so.
/// `had` is what was said before.
async fn name_apart(
    server: &mut Server,
    key: BlockKey,
    kind: String,
    had: Option<String>,
) -> Result<String, Refusal> {
    let session = server.view()?.session().key;
    let held = |server: &Server| {
        let mut blocks = server.view()?.blocks();
        let block = blocks.find(|block| block.key == key);
        Ok::<_, Refusal>(block.and_then(|block| block.name.clone()))
    };
    if held(server)?.is_some_and(|held| Some(held) != had) {
        return Ok(kind);
    }
    let request = Request::name_apart(key, kind.clone(), had);
    server.link.done(&request).await?;
    server.keep(session).await?;
    let made = held(server)?.filter(|name| Apart::makes(&kind, name));
    Ok(made.unwrap_or(kind))
}

pub(super) async fn clear(mut server: Server, target: Option<&str>) -> Done {
    let found = server.block_to_change(target).await?;
    let (at, key) = at_of(&mut server, &found).await?;
    let had = server.said_of(key).await?;
    let kept = had
        .clone()
        .and_then(Declared::chosen)
        .filter(|_| speaker().is_some());
    // A name that somebody else gave it is not this one's to take away.
    if kept.is_none()
        && let Some(name) = had.and_then(|had| had.name)
        && all(&mut server)
            .await?
            .iter()
            .any(|one| one.key == key && one.name.as_ref() == Some(&name))
    {
        name_block(&mut server, key, None).await?;
    }
    server.declare(key, kept.as_ref()).await?;
    if let Some(name) = kept.and_then(|kept| kept.name) {
        warn!("the name {name} stays: PHUX_AGENT_KIND says that an agent clears it");
        hint!("run `env -u PHUX_AGENT_KIND phux agent clear {at}` to take it away");
    }
    if server.json {
        return Ok(crate::output::json(&AgentClearDocument::new(at)));
    }
    outln!("{at}\t-");
    Ok(ExitCode::SUCCESS)
}

/// The block these words mean, or the one that this runs in, for what only
/// looks. The records of its session are read.
pub(super) async fn resolve(
    server: &mut Server,
    target: Option<&str>,
) -> Result<(String, BlockKey), Refusal> {
    let own = match target {
        Some(_) => None,
        None => server.own_block().await?,
    };
    let found: Match = match own {
        Some(own) => own,
        None => server.block_to_read(target).await?,
    };
    at_of(server, &found).await
}

async fn at_of(server: &mut Server, found: &Match) -> Result<(String, BlockKey), Refusal> {
    let key = watched(server, found).await?;
    Ok((super::asks::at_of(found.alias.0), key))
}

/// The block that was found, once its session is watched.
pub(super) async fn watched(server: &mut Server, found: &Match) -> Result<BlockKey, Refusal> {
    let key = same(&found.block.block).map_err(LinkError::from)?;
    let session = same(&found.session).map_err(LinkError::from)?;
    server.keep(session).await?;
    Ok(key)
}

/// A block, and what is known of the agent in it.
pub(super) struct One {
    alias: Alias,
    pub(super) key: BlockKey,
    /// Whether it says that it is one, or somebody did.
    pub(super) is_agent: bool,
    /// The block's own.
    name: Option<String>,
    /// Told with the block that the agent is in.
    is_session: bool,
    /// Whether a question of it is open.
    asks: bool,
    pub(super) record: AgentRecord,
    /// Grows when it says once more what it said before it was prompted.
    pub(super) said_again: u32,
    pub(super) report: AgentStateReport,
}

impl One {
    /// Add what was said of it to what was found out.
    pub(super) fn tell(&mut self, declared: Declared) {
        self.is_agent = true;
        declared.tell(&mut self.record);
        self.report.agent.label.clone_from(&self.record.name);
        let id = self.record.kind.as_ref().unwrap_or(&self.record.name);
        self.report.agent.id.clone_from(id);
        self.report.agent.kind = family(self.record.kind.as_deref());
        self.report.attention = self.record.effective_attention();
        // An integration finds here whether what it said still stands.
        let signal = "what `phux agent set` said";
        let source = AgentSource::new("agent_record", signal, 1.0, written(&self.record));
        self.report.sources.insert(0, source);
    }
}

/// The record in the words that integrations read back.
fn written(record: &AgentRecord) -> String {
    String::from_utf8_lossy(&record.encode()).into_owned()
}

/// Which agent this is, `claude` say. One that nobody knows is as declared.
fn family(kind: Option<&str>) -> AgentKind {
    kind.and_then(AgentKind::of_kind)
        .unwrap_or(AgentKind::DECLARED)
}

/// Every block of this host, in the order of their numbers.
pub(super) async fn all(server: &mut Server) -> Result<Vec<One>, Refusal> {
    let host = server.host().await?;
    let mut found = Vec::new();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        server.watch(line).await?;
        let mut here = read_all(server.view()?);
        // One that somebody said something of has the name that he gave it.
        for one in here.iter_mut().filter(|one| one.name.is_some()) {
            if let Some(declared) = server.said_of(one.key).await? {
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

/// An agent, as `phux config agents` sets it over what a plugin declares.
pub(crate) struct There {
    pub(crate) number: u32,
    pub(crate) record: AgentRecord,
    /// Whether a question of it is open.
    pub(crate) asks: bool,
}

/// The agents on the server at `socket`.
pub(crate) async fn agents_there(socket: &Path) -> Result<Vec<There>, Refusal> {
    let mut server = super::named::ask(socket).await?;
    let agents = all(&mut server).await?.into_iter();
    let there = agents.filter(|one| one.is_agent).map(|one| There {
        number: one.alias.0,
        record: one.record,
        asks: one.asks,
    });
    Ok(there.collect())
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
        let detail = status
            .and_then(|status| status.detail.clone())
            .and_then(|detail| serde_json::from_value::<Detail>(detail).ok())
            .unwrap_or_default();
        let program = detail.agent;
        let name = block.name.clone().or_else(|| program.clone());
        let name = name.unwrap_or_else(|| "unknown".to_owned());
        // Which agent it is, whatever a person calls its block.
        let id = program.clone().unwrap_or_else(|| name.clone());
        One {
            alias: block.alias,
            key: block.key,
            is_session: is_session(block),
            asks: view
                .live_of(block.key)
                .is_some_and(|live| !live.asks.is_empty()),
            is_agent: !is_session(block)
                && (block.facts.converses || said.is_some() || program.is_some()),
            name: block.name.clone(),
            record: AgentRecord {
                name,
                kind: program.clone(),
                state: said.and_then(AgentState::from_word).unwrap_or_default(),
                ..AgentRecord::default()
            },
            said_again: detail.said_again.unwrap_or_default(),
            report: AgentStateReport {
                agent_session: its,
                ..read(view, block, (status, said), (id, program.as_deref()))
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
    (id, program): (String, Option<&str>),
) -> AgentStateReport {
    let state = said.and_then(AgentState::from_word).unwrap_or_default();
    let title = status.and_then(|status| status.title.clone());
    let is_agent = said.is_some() || block.facts.converses || program.is_some();
    let id = if is_agent { id } else { "unknown".to_owned() };
    let label = title.clone().unwrap_or_else(|| id.clone());
    let source = |word: &str| AgentSource::new("status", "what its creator says", 1.0, word);
    let mut agent = AgentStateReport {
        terminal: super::asks::at_of(block.alias.0),
        session: view.session().name.clone(),
        window: "-".to_owned(),
        agent: AgentIdentity {
            id,
            label,
            kind: if is_agent {
                family(program)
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

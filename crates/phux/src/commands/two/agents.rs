//! `phux agent list`, `show`, `set` and `clear` on a 2.0 server.
//!
//! What an agent does is the live status of its block, which any creator may
//! report. Its name is the block's own, so `%NAME` finds it.

use std::process::ExitCode;
use std::time::Duration;

use phux_agent_session::names::{free_name, is_its_kind};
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

/// How often another one that took the same name is given time to leave it.
const LOOKS: u32 = 10;
const BETWEEN: Duration = Duration::from_millis(20);

/// Every pane with the agent in it, or with none: whoever looks for a pane to
/// drive starts here.
pub(super) async fn list(mut two: Two, flags: &ListFlags) -> Done {
    let mut agents = all(&mut two).await?;
    agents.retain(|one| {
        let state = one.report.state.as_str();
        let fits = flags.state.is_empty() || flags.state.iter().any(|wanted| wanted == state);
        !one.is_session
            && fits
            && flags
                .query
                .as_ref()
                .is_none_or(|query| one.report.matches_query(query))
    });
    let agents: Vec<_> = agents.into_iter().map(|one| one.report).collect();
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
    let had = two.said_of(key).await?.unwrap_or_default();
    let mut declared = Declared {
        name: Some(name.clone()),
        kind: flags.kind.clone().or(had.kind),
        attention: flags.attention.clone().map(AgentAttention::from),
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
    if is_its_kind(&record.name, record.kind.as_deref()) {
        record.name = name_apart(&mut two, key, &record.name, had.name.as_deref()).await?;
        declared.name = Some(record.name.clone());
    } else {
        name_block(&mut two, key, Some(&record.name)).await?;
    }
    two.declare(key, Some(&declared)).await?;
    if two.json {
        return Ok(crate::output::json(&AgentSetDocument::new(at, &record)));
    }
    outln!("{at}\t{}", written(&record));
    Ok(ExitCode::SUCCESS)
}

async fn name_block(two: &mut Two, key: BlockKey, name: Option<&str>) -> Result<(), Refusal> {
    let request = Request::rename_block(key, name.map(str::to_owned));
    two.link.done(&request).await?;
    Ok(())
}

/// Name the block after the `kind` of agent in it, with a number when another
/// has that name: `%claude` would reach neither of two. A name that somebody
/// else gave it stays, and only what is in it is then called so. `had` is what
/// was said before.
async fn name_apart(
    two: &mut Two,
    key: BlockKey,
    kind: &str,
    had: Option<&str>,
) -> Result<String, Refusal> {
    let mut given = had.map(str::to_owned);
    let mut looks = 0;
    loop {
        let all = all(two).await?;
        let own = all.iter().find(|one| one.key == key);
        let held = own.and_then(|own| Some((own.alias, own.name.as_deref()?)));
        if held.is_some_and(|(_, name)| given.as_deref() != Some(name)) {
            return Ok(kind.to_owned());
        }
        // Of two that took one name at once, the later pane gives it up, but
        // not if it got the name before this one did and saw nobody else.
        let is_same = |other: &&One| {
            other.key != key && held.is_some_and(|(_, name)| other.name.as_deref() == Some(name))
        };
        let is_later = |other: &One| held.is_some_and(|(at, _)| other.alias > at);
        let mut same = all.iter().filter(is_same).peekable();
        if same.peek().is_some() && looks < LOOKS && same.all(is_later) {
            looks += 1;
            tokio::time::sleep(BETWEEN).await;
            continue;
        }
        let others = all.iter().filter(|one| one.key != key);
        let held = held.map(|(_, name)| name);
        let name = free_name(kind, held, others.filter_map(|one| one.name.clone()));
        if held == Some(name.as_str()) {
            return Ok(name);
        }
        name_block(two, key, Some(&name)).await?;
        given = Some(name);
        looks = 0;
    }
}

pub(super) async fn clear(mut two: Two, target: Option<&str>) -> Done {
    let (at, key) = resolve(&mut two, target).await?;
    // A name that somebody else gave it is not this one's to take away.
    if let Some(name) = two.said_of(key).await?.and_then(|had| had.name)
        && all(&mut two)
            .await?
            .iter()
            .any(|one| one.key == key && one.name.as_ref() == Some(&name))
    {
        name_block(&mut two, key, None).await?;
    }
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
    two.keep(session).await?;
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
    pub(super) record: AgentRecord,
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
pub(super) async fn all(two: &mut Two) -> Result<Vec<One>, Refusal> {
    let host = two.host().await?;
    let mut found = Vec::new();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        two.watch(line).await?;
        let mut here = read_all(two.view()?);
        // One that somebody said something of has the name that he gave it.
        for one in here.iter_mut().filter(|one| one.name.is_some()) {
            if let Some(declared) = two.said_of(one.key).await? {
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
        // Which agent it is, whatever a person calls its block.
        let id = program.clone().unwrap_or_else(|| name.clone());
        One {
            alias: block.alias,
            key: block.key,
            is_session: is_session(block),
            is_agent: !is_session(block)
                && (block.facts.converses || said.is_some() || program.is_some()),
            name: block.name.clone(),
            record: AgentRecord {
                name,
                kind: program.clone(),
                state: said.and_then(AgentState::from_word).unwrap_or_default(),
                ..AgentRecord::default()
            },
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
        terminal: block.alias.to_string(),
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

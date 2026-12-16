//! The human glance over one listing: what each session's terminals are
//! doing, and which of them need a person (`docs/concepts.md#sessions-tabs-and-panes`).
//!
//! Pure projection over data a listing already holds: the `GET_STATE`
//! snapshot, the organization records beside it, and the `phux.agent/v1`
//! records. Nothing here reaches the wire; `--json` documents stay in
//! [`crate::session_list`].

use std::collections::HashMap;

use phux_client_runtime::activation::core_exec_state;
use phux_protocol::ids::{ResourceId, ResourceKey, ResourceKind};
use phux_protocol::wire::frame::{
    ExecState, Outcome, ResourceLifecycle, ResourceRecord, SessionLifetime, SessionRecord,
};
use phux_protocol::wire::info::{AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot};

use crate::agent_meta::{AgentAttention, AgentMetaState, AgentRecord};
use crate::org::OrgInventory;
use crate::resource;
use crate::selector::format_terminal_id;

/// How one terminal reads at a glance, most urgent first: the derived
/// `Ord` sorts a session's terminals exceptions first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Condition {
    /// Its agent is blocked on a person or asks for attention.
    Waiting,
    /// It exited with an error, or never started.
    Failed,
    /// A server restart lost track of it; it may still run.
    Lost,
    /// It runs.
    Running,
    /// It was never started (imported, or not yet launched).
    NotStarted,
    /// It ended cleanly, or was released.
    Done,
}

impl Condition {
    /// Whether a person has to act on it.
    #[must_use]
    pub const fn needs_you(self) -> bool {
        matches!(self, Self::Waiting | Self::Failed | Self::Lost)
    }
}

/// One terminal of a session, as the session and detail views print it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberGlance {
    /// The live selector (`@N`), or `None` for a record with no live
    /// execution here.
    pub live: Option<ResourceId>,
    /// The former handle of a stopped record on this server instance.
    pub finished: Option<ResourceId>,
    /// The organization key, when the server keeps records.
    pub key: Option<ResourceKey>,
    /// Where it is.
    pub condition: Condition,
    /// The state as words: `running`, `failed (exit 1)`, `lost`.
    pub status: String,
    /// The agent and its state (`claude blocked`), when one runs there.
    pub agent: Option<String>,
    /// The pane title.
    pub title: Option<String>,
    /// The working directory.
    pub cwd: Option<String>,
    /// Record revision and activation, for the detail view
    /// (`rev 4, run #2 completed`).
    pub record: Option<String>,
}

impl MemberGlance {
    /// The address a person types: the live or finished selector.
    #[must_use]
    pub fn selector(&self) -> String {
        self.id().map_or_else(|| "-".to_owned(), format_terminal_id)
    }

    /// Wire id of the pane, including a stopped record on this server.
    #[must_use]
    pub fn id(&self) -> Option<&ResourceId> {
        self.live.as_ref().or(self.finished.as_ref())
    }
}

/// One session at a glance: counts per [`Condition`] and the few facts that
/// change what a person expects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionGlance {
    /// Session name.
    pub name: String,
    /// Terminals whose agent waits on a person.
    pub waiting: u32,
    /// Terminals that failed.
    pub failed: u32,
    /// Terminals a restart lost track of.
    pub lost: u32,
    /// Terminals running.
    pub running: u32,
    /// Terminals never started.
    pub not_started: u32,
    /// Terminals ended cleanly.
    pub done: u32,
    /// Whether the session is deleted with its last terminal.
    pub ephemeral: bool,
    /// Terminals awaiting organization in Intake (independent of agent attention).
    pub to_organize: Option<u32>,
    /// Clients attached right now.
    pub attached_clients: u16,
}

impl SessionGlance {
    /// How many terminals need attention; Intake organization is counted separately.
    #[must_use]
    pub const fn needs_you(&self) -> u32 {
        self.waiting
            .saturating_add(self.failed)
            .saturating_add(self.lost)
    }

    /// Whether the session holds nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.waiting == 0
            && self.failed == 0
            && self.lost == 0
            && self.running == 0
            && self.not_started == 0
            && self.done == 0
    }

    const fn count(&mut self, condition: Condition) {
        let slot = match condition {
            Condition::Waiting => &mut self.waiting,
            Condition::Failed => &mut self.failed,
            Condition::Lost => &mut self.lost,
            Condition::Running => &mut self.running,
            Condition::NotStarted => &mut self.not_started,
            Condition::Done => &mut self.done,
        };
        *slot = slot.saturating_add(1);
    }
}

/// What a listing knows, borrowed together.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The `GET_STATE` snapshot.
    pub snapshot: &'a SessionSnapshot,
    /// Organization records, from a server that keeps them.
    pub organization: Option<&'a OrgInventory>,
    /// Each terminal's `phux.agent/v1` record.
    pub agents: &'a HashMap<ResourceId, AgentRecord>,
}

/// Every session's glance, in snapshot order.
#[must_use]
pub fn sessions(sources: Sources<'_>) -> Vec<(SessionGlance, &SessionInfo)> {
    let agents = Agents::new(sources);
    sources
        .snapshot
        .sessions
        .iter()
        .map(|session| (session_rows(&agents, session).0, session))
        .collect()
}

/// One session's glance.
#[must_use]
pub fn session_glance(sources: Sources<'_>, session: &SessionInfo) -> SessionGlance {
    session_rows(&Agents::new(sources), session).0
}

/// The glance and the ordered pane rows it counted, for `phux ls SESSION`.
#[must_use]
pub fn session_with_members(
    sources: Sources<'_>,
    session: &SessionInfo,
) -> (SessionGlance, Vec<MemberGlance>) {
    let (glance, rows) = session_rows(&Agents::new(sources), session);
    (glance, ordered(rows))
}

// Counts don't depend on order. Only sort rows a caller will display.
fn session_rows(agents: &Agents<'_>, session: &SessionInfo) -> (SessionGlance, Vec<MemberGlance>) {
    let sources = agents.sources;
    let record = record_of(sources.organization, session);
    let members = member_rows(agents, session, record);
    let mut glance = SessionGlance {
        name: session.name.clone(),
        attached_clients: session.attached_client_count,
        ..SessionGlance::default()
    };
    for member in &members {
        glance.count(member.condition);
    }
    let lifetime = record.map(|r| r.lifetime).or(session.lifetime);
    glance.ephemeral = lifetime == Some(SessionLifetime::Ephemeral);
    let is_intake = record.is_some_and(|r| {
        r.awaiting_organization
            || sources.organization.and_then(OrgInventory::intake) == Some(r.key)
    });
    if is_intake {
        glance.to_organize = Some(u32::try_from(members.len()).unwrap_or(u32::MAX));
    }
    (glance, members)
}

/// A glance over bare `terminals`, named `name`: all a hub can tell of a
/// satellite's session, since it holds no organization records for it.
#[must_use]
pub fn terminals_glance<'a>(
    sources: Sources<'_>,
    name: &str,
    terminals: impl IntoIterator<Item = &'a ResourceInfo>,
) -> SessionGlance {
    let mut glance = SessionGlance {
        name: name.to_owned(),
        ..SessionGlance::default()
    };
    let agents = Agents::new(sources);
    for info in terminals {
        glance.count(from_snapshot(&agents, info).condition);
    }
    glance
}

/// A session's terminals, exceptions first, then by selector.
#[must_use]
pub fn members(sources: Sources<'_>, session: &SessionInfo) -> Vec<MemberGlance> {
    let record = record_of(sources.organization, session);
    ordered(member_rows(&Agents::new(sources), session, record))
}

fn member_rows(
    agents: &Agents<'_>,
    session: &SessionInfo,
    record: Option<&SessionRecord>,
) -> Vec<MemberGlance> {
    let sources = agents.sources;
    match (sources.organization, record) {
        (Some(org), Some(record)) => org
            .members(&record.key)
            .filter(|member| member.kind != ResourceKind::AgentSession)
            .map(|member| {
                let live = member
                    .live
                    .as_ref()
                    .and_then(|id| resource::find(sources.snapshot, id));
                from_record(agents, member, live)
            })
            .collect(),
        _ => resource::terminals_in(sources.snapshot, session.id)
            .map(|info| from_snapshot(agents, info))
            .collect(),
    }
}

fn ordered(mut rows: Vec<MemberGlance>) -> Vec<MemberGlance> {
    rows.sort_by(|a, b| {
        a.condition
            .cmp(&b.condition)
            .then_with(|| live_order(a).cmp(&live_order(b)))
    });
    rows
}

fn live_order(member: &MemberGlance) -> (bool, Option<u32>) {
    (
        member.live.is_none(),
        member.live.as_ref().and_then(ResourceId::local_id),
    )
}

fn record_of<'a>(
    organization: Option<&'a OrgInventory>,
    session: &SessionInfo,
) -> Option<&'a SessionRecord> {
    let org = organization?;
    session
        .key
        .and_then(|key| org.session(&key))
        .or_else(|| org.session_by_live(session.id))
}

fn from_record(
    agents: &Agents<'_>,
    record: &ResourceRecord,
    live: Option<&ResourceInfo>,
) -> MemberGlance {
    let (condition, status) = record_condition(record);
    let revision = record.revision.get();
    let run = record.activation.as_ref().map_or_else(
        || "never run".to_owned(),
        |activation| {
            let outcome = activation
                .outcome
                .map_or_default(|outcome| format!(", {}", outcome_words(outcome)));
            format!(
                "run #{} {}{outcome}",
                activation.id.get(),
                exec_word(activation.state)
            )
        },
    );
    let mut member = MemberGlance {
        live: record.live.clone(),
        finished: record.finished.clone(),
        key: Some(record.key),
        condition,
        status,
        agent: None,
        title: record.name.clone(),
        cwd: None,
        record: Some(format!("rev {revision}, {run}")),
    };
    if let Some(info) = live {
        enrich(agents, &mut member, info);
    }
    member
}

fn from_snapshot(agents: &Agents<'_>, info: &ResourceInfo) -> MemberGlance {
    let (condition, status) = match (info.lifecycle, info.exit.as_ref()) {
        (ResourceLifecycle::Exited, Some(exit)) => {
            let outcome = match (exit.exit_status, exit.signal) {
                (Some(status), _) => Some(Outcome::Exited(status)),
                (None, Some(signal)) => Some(Outcome::Signaled(signal)),
                (None, None) => None,
            };
            activation_condition(ExecState::Completed, outcome)
        }
        (ResourceLifecycle::Exited, None) => (Condition::Done, "exited".to_owned()),
        _ => (Condition::Running, "running".to_owned()),
    };
    let mut member = MemberGlance {
        live: Some(info.id.clone()),
        finished: None,
        key: None,
        condition,
        status,
        agent: None,
        title: None,
        cwd: None,
        record: None,
    };
    enrich(agents, &mut member, info);
    member
}

/// Share one fallback index across the listing. A complete set of terminal
/// records needs neither a child scan nor an allocation.
struct Agents<'a> {
    sources: Sources<'a>,
    children: std::cell::OnceCell<HashMap<&'a ResourceId, &'a AgentFacet>>,
}

impl<'a> Agents<'a> {
    const fn new(sources: Sources<'a>) -> Self {
        Self {
            sources,
            children: std::cell::OnceCell::new(),
        }
    }

    fn child<'b>(&'b self, id: &'b ResourceId) -> Option<&'b AgentFacet> {
        // Spare small listings a second map. With one child per pane the
        // index won by 128 panes, even with sparse terminal records.
        let snapshot = self.sources.snapshot;
        if snapshot.resources.len() <= 256 {
            return resource::children_of(snapshot, id).find_map(|child| child.agent.as_ref());
        }
        self.children
            .get_or_init(|| {
                let mut children = HashMap::new();
                for info in &snapshot.resources {
                    if resource::is_agent_session(info)
                        && let (Some(parent), Some(agent)) = (&info.parent, &info.agent)
                    {
                        // As with children_of(...).find_map(...), snapshot order wins.
                        children.entry(parent).or_insert(agent);
                    }
                }
                children
            })
            .get(id)
            .copied()
    }
}

/// Title, directory, and agent from the live resource; a running terminal
/// whose agent waits on a person becomes [`Condition::Waiting`].
fn enrich(agents: &Agents<'_>, member: &mut MemberGlance, info: &ResourceInfo) {
    if info.title.is_some() {
        member.title.clone_from(&info.title);
    }
    member.cwd.clone_from(&info.cwd);
    let (name, state, attention) = if let Some(record) = agents.sources.agents.get(&info.id) {
        (
            record.name.as_str(),
            record.state,
            record.effective_attention(),
        )
    } else {
        let Some(facet) = agents.child(&info.id) else {
            return;
        };
        let state = AgentMetaState::from_word(&facet.state).unwrap_or_default();
        (facet.provider.as_str(), state, state.default_attention())
    };
    member.agent = Some(format!("{name} {}", state.as_str()));
    if member.condition == Condition::Running && attention == AgentAttention::High {
        member.condition = Condition::Waiting;
        "waiting".clone_into(&mut member.status);
    }
}

/// The status of a pane a server stop ended, until it is restored.
const RESTART_ENDED: &str = "stopped by restart";

fn record_condition(record: &ResourceRecord) -> (Condition, String) {
    match record.activation.as_ref() {
        None => (Condition::NotStarted, "not started".to_owned()),
        // Waiting for a restore, not finished: say why it stopped.
        Some(_) if record.ended_by_restart() => (Condition::Done, RESTART_ENDED.to_owned()),
        Some(activation) => activation_condition(activation.state, activation.outcome),
    }
}

/// Signals a person sends to stop work on purpose: hang-up, interrupt,
/// kill, terminate. Any other signal is a crash.
const DELIBERATE_SIGNALS: [i32; 4] = [1, 2, 9, 15];

fn activation_condition(state: ExecState, outcome: Option<Outcome>) -> (Condition, String) {
    match state {
        ExecState::Starting | ExecState::Running | ExecState::Stopping => {
            (Condition::Running, exec_word(state).to_owned())
        }
        ExecState::Failed => (Condition::Failed, "failed to start".to_owned()),
        ExecState::Lost => (Condition::Lost, "lost".to_owned()),
        ExecState::Abandoned => (Condition::Done, "abandoned".to_owned()),
        // A newer server's state: nothing to act on that this build can name.
        ExecState::Unknown(_) => (Condition::Running, exec_word(state).to_owned()),
        ExecState::Completed => match outcome {
            Some(Outcome::Exited(status)) if status != 0 => {
                (Condition::Failed, format!("failed (exit {status})"))
            }
            Some(Outcome::Signaled(signal)) if !DELIBERATE_SIGNALS.contains(&signal) => {
                (Condition::Failed, format!("failed (signal {signal})"))
            }
            _ => (Condition::Done, "done".to_owned()),
        },
    }
}

/// The stable word for an activation's execution state.
const fn exec_word(state: ExecState) -> &'static str {
    match core_exec_state(state) {
        Some(state) => state.as_str(),
        None => "unknown",
    }
}

fn outcome_words(outcome: Outcome) -> String {
    match outcome {
        Outcome::Exited(status) => format!("exit {status}"),
        Outcome::Signaled(signal) => format!("signal {signal}"),
        _ => "end unobserved".to_owned(),
    }
}

#[cfg(test)]
mod tests;

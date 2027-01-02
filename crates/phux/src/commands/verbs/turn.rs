//! `phux agent wait`, `prompt` and `send-keys`. What counts
//! as a transition, and all that is printed, is the same as on a 1.x one.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use phux_client::agent_meta::{AgentMetaState, AgentRecord};
use phux_client::agent_prompt::{
    Delivery, PromptError, PromptOutcome, Refusal as Refused, prompt_events, validate_batch,
    validate_prompt_text,
};
use phux_client::agent_wait::{
    AgentWaitResult, EdgeSource, EdgeTracker, FleetAgentMatch, FleetAgentWaitResult, ObservedEdge,
    Verdict,
};
use phux_client::wait::DEFAULT_POLL_INTERVAL;
use phux_core::block::BlockKey;
use phux_protocol::ResourceId;
use phux_protocol::input::InputEvent;

use super::agents::{One, all, resolve, watched};
use super::declared::Declared;
use super::send_keys::{Quiet, quiet};
use super::{Done, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::agent::action_flags::{PromptFlags, SendKeysFlags, WaitFlags};
use crate::commands::agent::turn::{
    FailureVerb, departed, identity_mismatch, no_gate, no_record, refusal_of, report_any_agent,
    report_delivered, report_prompt, report_wait, resolve_until,
};
use crate::commands::duration::DurationArg;
use crate::commands::send_keys::key_spec_refusal;

type States = Vec<AgentMetaState>;

pub(super) async fn wait(mut server: Server, target: Option<&str>, flags: &WaitFlags) -> Done {
    let until = states(&flags.until)?;
    let deadline = flags.timeout.map(|time| Instant::now() + time.get());
    if flags.any {
        return any(server, &until, deadline).await;
    }
    let (at, key) = resolve(&mut server, target).await?;
    let declared = server.said_of(key).await?;
    let agent = server.agent_in(key, declared.as_ref())?;
    let agent = agent.ok_or_else(|| no_record(&at))?;
    let before = (agent.record, agent.said_again);
    let waited = server.transition(key, before, &until, deadline).await?;
    let block = ResourceId::local(number(&at));
    let mut agents = all(&mut server).await?.into_iter();
    let report = agents.find(|one| one.key == key).map(|one| one.report);
    Ok(report_wait(&block, &waited, report.as_ref(), server.json))
}

fn states(until: &[String]) -> Result<States, Refusal> {
    resolve_until(until).map_err(|why| Refusal::from_error(why, EXIT_USAGE))
}

fn number(at: &str) -> u32 {
    let number = at.rsplit('@').next().and_then(|number| number.parse().ok());
    number.unwrap_or_default()
}

/// The first of all agents here that gets to one of these states. A session
/// is told of only to those that watch it, and an agent may come in any, so
/// they are read again and again.
async fn any(mut server: Server, until: &States, deadline: Option<Instant>) -> Done {
    let mut known: HashMap<BlockKey, Seen> = HashMap::new();
    let mut result = FleetAgentWaitResult {
        matched: None,
        agents: 0,
        edges: 0,
        polls: 0,
        pushes: 0,
    };
    loop {
        let agents = all(&mut server).await?;
        result.agents = agents.iter().filter(|one| one.is_agent).count();
        for one in agents.into_iter().filter(|one| one.is_agent) {
            let new = || Seen::new(one.record.state, one.said_again, until);
            let seen = known.entry(one.key).or_insert_with(new);
            let had = seen.tracker.edges();
            // One that goes away is none to wait for any more.
            let verdict = seen.observe(Some(&one));
            let (tracker, record) = (&seen.tracker, one.record);
            result.edges += tracker.edges() - had;
            if let Verdict::Satisfied { from, to } = verdict {
                result.matched = Some(FleetAgentMatch {
                    terminal: ResourceId::local(number(&one.report.terminal)),
                    baseline: tracker.baseline(),
                    edge: polled(from, to),
                    record,
                });
                return Ok(report_any_agent(&result, Some(one.report), server.json));
            }
        }
        if deadline.is_some_and(|at| Instant::now() >= at) {
            return Ok(report_any_agent(&result, None, server.json));
        }
        tokio::time::sleep(DEFAULT_POLL_INTERVAL).await;
        result.polls += 1;
    }
}

const fn polled(from: AgentMetaState, to: AgentMetaState) -> ObservedEdge {
    ObservedEdge {
        from,
        to,
        via: EdgeSource::Poll,
    }
}

pub(super) async fn prompt(
    mut server: Server,
    target: &str,
    text: &str,
    flags: &PromptFlags,
) -> Done {
    let names_a_gate =
        !flags.until.is_empty() || (flags.timeout.is_some() && flags.when_quiet.is_none());
    if !flags.wait && names_a_gate {
        return Err(no_gate());
    }
    let until = states(&flags.until)?;
    let started = Instant::now();
    let sent = Sent {
        verb: FailureVerb {
            name: "agent prompt",
            busy_code: codes::INPUT_BUSY,
            recovery_operation: None,
        },
        expect_agent: flags.expect_agent.as_deref(),
        expect_kind: flags.expect_kind.as_deref(),
        quiet: quiet(flags.when_quiet, flags.timeout),
    };
    let checked = validate_prompt_text(text).map(|()| prompt_events(text));
    let (at, key, said_again, mut outcome) = sent.send(&mut server, target, checked).await?;
    if flags.wait {
        let deadline = flags.timeout.map(DurationArg::get);
        let deadline = deadline.map(|time| Instant::now() + time);
        let before = (outcome.agent.clone(), said_again);
        outcome.wait = Some(server.transition(key, before, &until, deadline).await?);
    }
    let elapsed = millis(started.elapsed());
    Ok(report_prompt(&at, &outcome, elapsed, server.json))
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

pub(super) async fn send_keys(
    mut server: Server,
    target: &str,
    keys: &[String],
    flags: &SendKeysFlags,
) -> Done {
    phux_client::send_keys::check_keys(keys).map_err(|why| key_spec_refusal(&why))?;
    let events = phux_client::send_keys::events_for(keys);
    let sent = Sent {
        verb: FailureVerb {
            name: "agent send-keys",
            busy_code: codes::TRANSPORT,
            recovery_operation: None,
        },
        expect_agent: flags.expect_agent.as_deref(),
        expect_kind: flags.expect_kind.as_deref(),
        quiet: None,
    };
    let (at, _, _, outcome) = sent.send(&mut server, target, Ok(events)).await?;
    Ok(report_delivered(server.json, &at, &outcome, keys.len()))
}

/// Input for the agent that is expected, and for no other.
struct Sent<'a> {
    verb: FailureVerb<'a>,
    expect_agent: Option<&'a str>,
    expect_kind: Option<&'a str>,
    quiet: Option<Quiet>,
}

impl Sent<'_> {
    async fn send(
        &self,
        server: &mut Server,
        target: &str,
        events: Result<Vec<InputEvent>, Refused>,
    ) -> Result<(String, BlockKey, u32, PromptOutcome), Refusal> {
        let found = server.block(target).await?;
        let at = super::asks::at_of(found.alias.0);
        let socket = server.socket.clone();
        let refuse = |why| refusal_of(&self.verb, &at, &socket, &PromptError::Refused(why));
        let events = events.map_err(refuse)?;
        validate_batch(&events).map_err(refuse)?;
        let key = watched(server, &found).await?;
        let declared = server.said_of(key).await?;
        let agent = server.agent_in(key, declared.as_ref())?;
        let agent = agent.ok_or_else(|| refuse(Refused::NoAgentRecord))?;
        let (agent, said_again) = (agent.record, agent.said_again);
        if let Some(other) = identity_mismatch(&agent, self.expect_agent, self.expect_kind) {
            return Err(refuse(Refused::AgentMismatch(other)));
        }
        // The state that a program told of outlives it, so without a name
        // nobody can tell whether it still reads there.
        let Some(kind) = agent.kind.clone() else {
            return Err(refuse(Refused::NoAgentRecord));
        };
        let started = Instant::now();
        let sent = server
            .type_in(&found, &events, self.quiet, Some(kind))
            .await;
        let operation = sent?;
        let outcome = PromptOutcome {
            delivery: Delivery::Acked,
            operation_id: operation.to_string(),
            pre_submit_state: agent.state,
            agent,
            attempts: 1,
            submit_ms: millis(started.elapsed()),
            wait: None,
            degraded_to_polling: false,
        };
        Ok((at, key, said_again, outcome))
    }
}

/// What was seen of one agent.
struct Seen {
    tracker: EdgeTracker,
    said_again: u32,
}

impl Seen {
    fn new(state: AgentMetaState, said_again: u32, until: &States) -> Self {
        Self {
            tracker: EdgeTracker::new(state, until),
            said_again,
        }
    }

    /// One that says the same once more has worked in between.
    fn observe(&mut self, now: Option<&One>) -> Verdict {
        let Some(one) = now else {
            return self.tracker.observe(None);
        };
        let is_again = one.said_again > self.said_again;
        self.said_again = one.said_again;
        if is_again && one.record.state == self.tracker.last() {
            let worked = AgentRecord {
                state: AgentMetaState::Working,
                ..one.record.clone()
            };
            let verdict = self.tracker.observe(Some(&worked));
            if verdict != Verdict::Pending {
                return verdict;
            }
        }
        self.tracker.observe(Some(&one.record))
    }
}

impl Server {
    /// The agent in a block whose session is watched, and what was said of it.
    pub(super) fn agent(
        &self,
        key: BlockKey,
        declared: Option<&Declared>,
    ) -> Result<Option<AgentRecord>, Refusal> {
        Ok(self.agent_in(key, declared)?.map(|one| one.record))
    }

    fn agent_in(&self, key: BlockKey, declared: Option<&Declared>) -> Result<Option<One>, Refusal> {
        let agents = super::agents::read_all(self.view()?);
        let one = agents.into_iter().find(|one| one.key == key);
        let one = one.map(|mut one| {
            if let Some(declared) = declared {
                one.tell(declared.clone());
            }
            one
        });
        Ok(one.filter(|one| one.is_agent))
    }

    /// Wait until the agent in `key`, which was `before` and had said so again
    /// that often, gets to one of
    /// these states.
    async fn transition(
        &mut self,
        key: BlockKey,
        (before, said_again): (AgentRecord, u32),
        until: &States,
        deadline: Option<Instant>,
    ) -> Result<AgentWaitResult, Refusal> {
        self.waits = true;
        let mut seen = Seen::new(before.state, said_again, until);
        let mut waited = AgentWaitResult {
            edge: None,
            baseline: before.state,
            last: before.state,
            record: Some(before),
            edges: 0,
            polls: 0,
            pushes: 0,
        };
        let declared = self.said_of(key).await?;
        loop {
            let now = self.agent_in(key, declared.as_ref())?;
            let verdict = seen.observe(now.as_ref());
            let now = now.map(|one| one.record);
            waited.last = seen.tracker.last();
            waited.edges = seen.tracker.edges();
            match verdict {
                Verdict::Pending => {}
                Verdict::Satisfied { from, to } => {
                    waited.record = now;
                    waited.edge = Some(ObservedEdge {
                        from,
                        to,
                        via: EdgeSource::Push,
                    });
                    return Ok(waited);
                }
                Verdict::Departed { from, reason } => {
                    return Err(departed(waited.record.as_ref(), from, reason));
                }
            }
            waited.record = now;
            let left = deadline.map(|at| at.saturating_duration_since(Instant::now()));
            let next = self.link.next();
            let told = match left {
                Some(left) => match tokio::time::timeout(left, next).await {
                    Ok(told) => told,
                    Err(_) => return Ok(waited),
                },
                None => next.await,
            };
            match told {
                // The next server has the same agents, and tells of them anew.
                Err(why) if why.is_lost() => {
                    let left = deadline.map(|at| at.saturating_duration_since(Instant::now()));
                    let left = left.unwrap_or(Duration::MAX);
                    match tokio::time::timeout(left, self.again()).await {
                        Ok(again) => again?,
                        Err(_) => return Ok(waited),
                    }
                }
                told => drop(told?),
            }
            waited.pushes += 1;
        }
    }
}

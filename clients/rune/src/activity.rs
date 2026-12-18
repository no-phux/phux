//! What each terminal is doing, from the runtime's events: its declared
//! agent and state, a running shell command, how the last one ended, and
//! a bell. The sidebar and palette draw from it; ⌘J jumps to whatever
//! needs a person.
//!
//! The attention rules: a blocked agent, one that
//! finished, or one declaring high attention needs you; the shown terminal
//! never does, since you are looking at it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use phux_client_core::agent_record::{AgentAttention, AgentState, parse_agent_record};
use phux_client_runtime::control::Event;
use phux_design::{State, ToneInput};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::PaneUnseen;

/// A shell command this long that finishes off screen is worth a mark.
const LONG_COMMAND: Duration = Duration::from_secs(5);

mod seen;

/// Shared by question timestamps and their captions.
pub(crate) fn question_now() -> Instant {
    #[cfg(test)]
    if let Some(now) = crate::test_support::QUESTION_TIME.get() {
        return now;
    }
    Instant::now()
}

#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one pane, not states of one machine"
)]
pub(crate) struct Activity {
    /// The declared agent's name and state, with its attention.
    pub agent: Option<Agent>,
    /// The agent is waiting on a question.
    pub asked: bool,
    /// The question, when the stream announced it; a gap can leave `asked`
    /// set with nothing to show.
    pub ask: Option<Ask>,
    /// When the shell command now running started (OSC 133).
    pub command_since: Option<Instant>,
    /// A reconnect left that command in doubt: it may have ended in the gap.
    pub unproven: bool,
    /// A long command finished off screen with this exit code; cleared once seen.
    #[expect(
        clippy::option_option,
        reason = "None: nothing finished; Some(None): finished without a code"
    )]
    pub finished: Option<Option<i32>>,
    /// The exit code of the last shell command that reported one (OSC 133),
    /// seen or not.
    pub last_exit: Option<i32>,
    /// Rang its bell off screen; cleared once seen.
    pub bell: bool,
    /// Something under it runs outside the foreground: a backgrounded job,
    /// or a command an idle agent left watching.
    pub background: bool,
    /// An agent finished off screen; cleared once seen.
    pub done_unseen: bool,
    /// The server's mark (`phux.unseen/v1`), which overrules the three above;
    /// `None` when its server keeps none.
    unseen: Option<PaneUnseen>,
    /// When the mark last changed, for ranking what needs you.
    pub changed_at: Option<Instant>,
}

/// A question an agent is waiting on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub id: String,
    pub text: String,
    pub suggestions: Vec<String>,
    /// When it started waiting, when known.
    pub since: Option<Instant>,
}

/// How ACP question ids start (`phux-agent-host`): the agent runs behind the
/// protocol, not at a shell, and the terminal refuses typing.
const ACP_QUESTION: &str = "acp-question:";

impl Ask {
    /// Whether typing into the terminal can answer it.
    pub fn typed(&self) -> bool {
        !self.id.starts_with(ACP_QUESTION)
    }

    /// Whether Rune can send an answer to it: typed, and naming itself. An
    /// ask with no id can't be told from the next one, so the runtime
    /// refuses to type into it; it is answered in its pane.
    pub fn answerable(&self) -> bool {
        self.typed() && !self.id.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Agent {
    pub name: String,
    /// Its kind slug, when declared.
    pub kind: Option<String>,
    pub state: AgentState,
    pub attention: AgentAttention,
}

/// The one mark a row shows, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    /// An agent is blocked or asking.
    Blocked,
    /// An agent finished while you were elsewhere.
    Done,
    /// A command failed off screen.
    Failed,
    /// The bell rang off screen.
    Bell,
    /// An agent is working.
    Working,
    /// A shell command is running.
    Running,
    /// Idle, with work still running in the background.
    Background,
    /// A command succeeded off screen.
    Succeeded,
    /// An agent is idle.
    Idle,
    None,
}

impl Mark {
    /// Whether this mark asks for a person.
    pub const fn needs_you(self) -> bool {
        matches!(self, Self::Blocked | Self::Done | Self::Failed | Self::Bell)
    }

    /// Whether something is in progress. Drawn still: anything that moves
    /// here would keep the window drawing for as long as an agent works.
    pub const fn live(self) -> bool {
        matches!(self, Self::Working | Self::Running)
    }

    /// The ladder state this mark draws as; `None` for the bell,
    /// an event with its own mark, not a state. A command that succeeded
    /// off screen is a result not yet seen, so `done`.
    pub const fn state(self) -> Option<State> {
        Some(match self {
            Self::Blocked => State::NeedsYou,
            Self::Failed => State::Failed,
            Self::Done | Self::Succeeded => State::Done,
            Self::Working | Self::Running | Self::Background => State::Working,
            Self::Idle => State::Idle,
            Self::None => State::Unknown,
            Self::Bell => return None,
        })
    }

    /// The mark's word, from the status vocabulary; empty for none.
    pub fn word(self) -> &'static str {
        self.state().map_or_else(
            || phux_design::word("bell").unwrap_or_default(),
            |state| state.word().unwrap_or_default(),
        )
    }
}

/// The protocol's declared state as the design language's agent fact.
const fn agent_fact(state: AgentState) -> phux_design::Agent {
    match state {
        AgentState::Working => phux_design::Agent::Working,
        AgentState::Blocked => phux_design::Agent::Blocked,
        AgentState::Idle => phux_design::Agent::Idle,
        AgentState::Done => phux_design::Agent::Done,
        AgentState::Unknown => phux_design::Agent::Unknown,
    }
}

/// What a row shows of a terminal: an event that leaves this alone changes
/// nothing on screen, so it asks for no frame.
type Face = (Mark, Option<Agent>, Option<Ask>);

/// Whether going from `before` to `after` is news a row moves for: an
/// agent's state, name or question, or a mark asking for a person.
fn news(before: &Face, after: &Face) -> bool {
    let agent = |m: Mark| matches!(m, Mark::Blocked | Mark::Done | Mark::Working | Mark::Idle);
    let marks = before.0 != after.0
        && [before.0, after.0]
            .iter()
            .any(|&m| agent(m) || m.needs_you());
    marks || before.1 != after.1 || before.2 != after.2
}

/// The terminal an event is about, when it is one this folds.
const fn subject(event: &Event) -> Option<&ResourceId> {
    match event {
        Event::AgentMetadata { terminal_id, .. }
        | Event::AgentAskedState { terminal_id, .. }
        | Event::AgentAsked { terminal_id, .. }
        | Event::CommandStarted { terminal_id }
        | Event::CommandFinished { terminal_id, .. }
        | Event::Bell { terminal_id }
        | Event::BackgroundWork { terminal_id, .. }
        | Event::TerminalClosed { terminal_id, .. } => Some(terminal_id),
        _ => None,
    }
}

fn declared(value: Option<&[u8]>) -> Option<Agent> {
    value
        .and_then(parse_agent_record)
        .filter(|r| !r.name.is_empty())
        .map(|r| {
            let attention = r.effective_attention().0;
            Agent {
                name: r.name,
                kind: r.kind,
                state: r.state,
                attention,
            }
        })
}

impl Activity {
    fn declare(&mut self, agent: Option<Agent>, on_screen: bool) {
        let was = self.agent.as_ref().map(|a| a.state);
        let finished = agent.as_ref().is_some_and(|a| a.state == AgentState::Done);
        if finished && was != Some(AgentState::Done) && !on_screen {
            self.done_unseen = true;
        }
        if !finished {
            self.done_unseen = false;
        }
        self.agent = agent;
    }

    /// A question announced again keeps the wait it already had.
    fn asking(&mut self, ask: Ask) {
        let same = self.ask.as_ref().filter(|old| old.id == ask.id);
        let since = same.map_or(ask.since, |old| old.since);
        self.asked = true;
        self.ask = Some(Ask { since, ..ask });
    }

    fn command_ended(&mut self, exit_code: Option<i32>, on_screen: bool) {
        self.unproven = false;
        self.last_exit = exit_code;
        let long = self
            .command_since
            .take()
            .is_some_and(|since| since.elapsed() >= LONG_COMMAND);
        if long && !on_screen {
            self.finished = Some(exit_code);
        }
    }

    fn fold(&mut self, event: &Event, on_screen: bool) {
        match event {
            Event::AgentMetadata { value, .. } => {
                self.declare(declared(value.as_deref()), on_screen);
            }
            Event::AgentAskedState { asked, .. } => {
                self.asked = *asked;
                if !*asked {
                    self.ask = None;
                }
            }
            Event::AgentAsked {
                question_id,
                text,
                suggestions,
                waiting_seconds,
                ..
            } => {
                let waited = Duration::from_secs(waiting_seconds.unwrap_or(0));
                let now = question_now();
                self.asking(Ask {
                    id: question_id.clone(),
                    text: text.clone(),
                    suggestions: suggestions.clone(),
                    since: Some(now.checked_sub(waited).unwrap_or(now)),
                });
            }
            Event::CommandStarted { .. } => {
                self.command_since = Some(Instant::now());
                self.unproven = false;
                self.finished = None;
            }
            Event::CommandFinished { exit_code, .. } => self.command_ended(*exit_code, on_screen),
            Event::Bell { .. } if !on_screen => self.bell = true,
            Event::BackgroundWork { running, .. } => self.background = *running,
            _ => {}
        }
    }

    /// The terminal's facts as the design language's input, for
    /// [`phux_design::tone_of`], the one mapping every client shares. A
    /// long shell command that ended off screen is the terminal's result:
    /// failed on a nonzero code, else done and not yet seen. A shell
    /// command under way, or work left in the background, is work. Rune
    /// sees no pane exit (a closed terminal leaves the tree) and reports a
    /// lost link window-wide, so `exit`, `crashed` and `link` stay unset.
    pub(crate) fn tone_input(&self) -> ToneInput {
        let declared = self.agent.as_ref().map(|a| agent_fact(a.state));
        let (agent, failed) = match self.held_finish() {
            Some(Some(code)) if code != 0 => (declared, true),
            // A working or blocked agent outranks a shell result.
            Some(_) => match declared {
                Some(phux_design::Agent::Working | phux_design::Agent::Blocked) => {
                    (declared, false)
                }
                _ => (Some(phux_design::Agent::Done), false),
            },
            None => (declared, false),
        };
        // Shell work under an agent at rest is work, below a held result.
        let shell_work = self.command_since.is_some() || self.background;
        let held = self.held_done() || self.held_finish().is_some();
        let agent = match agent {
            Some(phux_design::Agent::Working | phux_design::Agent::Blocked) => agent,
            _ if shell_work && !held => Some(phux_design::Agent::Working),
            other => other,
        };
        let done = agent == Some(phux_design::Agent::Done);
        ToneInput {
            agent,
            attention: self
                .agent
                .as_ref()
                .is_some_and(|a| a.attention == AgentAttention::High),
            asked: self.asked,
            // A failed command reads as a failed exit; tone_of ranks it.
            exit: failed.then_some(1),
            // A result is unseen while it is held for you off screen.
            seen: done && !held,
            ..ToneInput::default()
        }
    }

    /// The ladder state, through [`phux_design::tone_of`].
    pub(crate) fn state(&self) -> State {
        phux_design::tone_of(&self.tone_input())
    }

    /// The row's mark: the ladder state, refined by what Rune knows of the
    /// shell (a running command, background work, a command's result) and
    /// with an unanswered bell above the quiet rungs.
    fn mark(&self) -> Mark {
        let shell = || {
            if self.command_since.is_some() {
                Mark::Running
            } else {
                Mark::Background
            }
        };
        let agent_working = self
            .agent
            .as_ref()
            .is_some_and(|a| a.state == AgentState::Working);
        match self.state() {
            State::NeedsYou => Mark::Blocked,
            State::Failed | State::Lost => Mark::Failed,
            State::Done if self.held_done() => Mark::Done,
            State::Done => Mark::Succeeded,
            _ if self.held_bell() => Mark::Bell,
            State::Working if agent_working => Mark::Working,
            State::Working => shell(),
            State::DoneSeen | State::Idle => Mark::Idle,
            State::Unknown | State::Ended => Mark::None,
        }
    }

    fn face(&self) -> Face {
        (self.mark(), self.agent.clone(), self.ask.clone())
    }
}

#[derive(Debug, Default)]
pub struct Activities {
    terminals: HashMap<ResourceId, Activity>,
    revision: u64,
    /// Bumped when an agent's state, name or question changes, or a mark
    /// comes or goes that asks for a person: news. Not a shell command
    /// starting or finishing, which every typed line does.
    news: u64,
    /// Bumped when a terminal's last exit code changes. No row shows it,
    /// so it moves no [`Self::revision`]; a plugin's `{exit}` reads it.
    exits: u64,
}

impl Activities {
    /// Fold one event in. Terminals in `on_screen` are in front of you and
    /// collect no marks. True when what a row shows changed; a busy agent's
    /// steady stream of restatements and commands is not that.
    pub fn apply(&mut self, event: &Event, on_screen: &[ResourceId]) -> bool {
        let Some(id) = subject(event) else {
            return false;
        };
        let before = self.terminals.get(id).map(Activity::face);
        let exit = self.last_exit(id);
        if matches!(event, Event::TerminalClosed { .. }) {
            self.terminals.remove(id);
        } else {
            let entry = self.terminals.entry(id.clone()).or_default();
            entry.fold(event, on_screen.contains(id));
        }
        if self.last_exit(id) != exit {
            self.exits += 1;
        }
        self.settled(id, before)
    }

    /// How many times a last exit code changed: a reader of `{exit}`
    /// compares it to the count it last drew.
    pub const fn exits(&self) -> u64 {
        self.exits
    }

    /// Note what moved since `before`: a mark's change dates it for ⌘J.
    fn settled(&mut self, id: &ResourceId, before: Option<Face>) -> bool {
        let before = before.unwrap_or((Mark::None, None, None));
        let after = self.terminals.get_mut(id);
        let face = after
            .as_ref()
            .map_or((Mark::None, None, None), |a| a.face());
        if face == before {
            return false;
        }
        if let Some(entry) = after.filter(|_| face.0 != before.0) {
            entry.changed_at = Some(Instant::now());
        }
        self.revision += 1;
        self.news += u64::from(news(&before, &face));
        true
    }

    /// A new connection is up, and a terminal the server no longer lists is
    /// gone. A command that ended in the gap never reports it, but one still
    /// running will, and clearing that would lose its finish: each stays
    /// until [`Self::prove`] hears otherwise. Declarations and questions come
    /// back on their own, as the runtime re-reads them. True when a row changed.
    pub fn reconnected(&mut self, listed: &[ResourceId]) -> bool {
        let count = self.terminals.len();
        self.terminals.retain(|id, _| listed.contains(id));
        for entry in self.terminals.values_mut() {
            entry.unproven = entry.command_since.is_some();
        }
        let changed = self.terminals.len() != count;
        self.revision += u64::from(changed);
        changed
    }

    /// Whether a reconnect left any command in doubt.
    pub fn unproven(&self) -> bool {
        self.terminals.values().any(|a| a.unproven)
    }

    /// Settle what `running` can answer for among `ids`. `None` is no answer,
    /// as with no replica yet or on the alternate screen. True when a row changed.
    pub fn prove(
        &mut self,
        ids: &[ResourceId],
        running: impl Fn(&ResourceId) -> Option<bool>,
    ) -> bool {
        let mut changed = false;
        for id in ids {
            let Some(entry) = self.terminals.get_mut(id).filter(|a| a.unproven) else {
                continue;
            };
            let Some(running) = running(id) else {
                continue;
            };
            let before = entry.face();
            entry.unproven = false;
            if !running {
                entry.command_since = None;
            }
            changed |= self.settled(id, Some(before));
        }
        changed
    }

    /// The terminal came on screen: what it was holding for you is seen.
    pub fn seen(&mut self, id: &ResourceId) {
        let before = self.terminals.get(id).map(Activity::face);
        if let Some(entry) = self.terminals.get_mut(id) {
            entry.see();
        }
        self.settled(id, before);
    }

    /// Moves whenever a mark, name or question does.
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Moves when an agent or a mark that asks for a person changes what a
    /// row shows, not when a shell runs a command (see [`Self::news`]).
    pub const fn news(&self) -> u64 {
        self.news
    }

    pub fn mark(&self, id: &ResourceId) -> Mark {
        self.terminals.get(id).map_or(Mark::None, Activity::mark)
    }

    /// Whether `id` waits on a person: a mark that needs you, but not a
    /// bell rung where no agent runs, which asks nobody anything.
    pub fn waits_on_you(&self, id: &ResourceId) -> bool {
        let mark = self.mark(id);
        mark.needs_you() && !(mark == Mark::Bell && self.agent_name(id).is_none())
    }

    /// When the terminal's mark last changed.
    pub fn changed_at(&self, id: &ResourceId) -> Option<Instant> {
        self.terminals.get(id)?.changed_at
    }

    /// Whether work runs outside the terminal's foreground.
    pub fn background(&self, id: &ResourceId) -> bool {
        self.terminals.get(id).is_some_and(|a| a.background)
    }

    /// The question `id` is waiting on, when one is known.
    pub fn ask(&self, id: &ResourceId) -> Option<&Ask> {
        self.terminals.get(id)?.ask.as_ref()
    }

    fn agent(&self, id: &ResourceId) -> Option<&Agent> {
        self.terminals.get(id)?.agent.as_ref()
    }

    pub fn agent_name(&self, id: &ResourceId) -> Option<&str> {
        self.agent(id).map(|a| a.name.as_str())
    }

    /// The declared agent's state, as its record spells it (`working`).
    pub fn agent_state(&self, id: &ResourceId) -> Option<&'static str> {
        self.agent(id).map(|a| a.state.as_str())
    }

    /// The exit code of the terminal's last shell command, when it reported one.
    pub fn last_exit(&self, id: &ResourceId) -> Option<i32> {
        self.terminals.get(id)?.last_exit
    }

    /// The declared agent's kind slug, as in `claude`.
    pub fn agent_kind(&self, id: &ResourceId) -> Option<&str> {
        self.agent(id)?.kind.as_deref()
    }
}

#[cfg(test)]
mod tests;

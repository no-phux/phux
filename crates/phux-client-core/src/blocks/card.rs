//! [`Card`]: a block this client can't draw, in words.

use phux_core::block::{
    Attribution, Block, BlockKey, Evidence, Home, Kept, Open, Outcome, Party, Run, RunState,
    unknown_needs,
};
use phux_core::{PrincipalId, Stamp};

use super::live::{Activity, Down, DownWhy, Live};
use super::view::SessionView;

/// What to show in place of a block's own output: whoever made it, however
/// it is, and what still works. Every client says it with these words.
///
/// It names a creator and never asks which one it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The block.
    pub block: BlockKey,
    /// What to call it ([`title`]).
    pub title: String,
    /// The creator and the flavor, such as `acme.board / wide`. Empty when
    /// this client may not see the block.
    pub made_by: String,
    /// Its number, such as `@7`.
    pub number: Option<String>,
    /// How it is.
    pub state: State,
    /// One plain line about that, from its creator or the server.
    pub note: Option<String>,
    /// Who started it.
    pub started_by: String,
    /// What can still be asked of it, in the order to offer it.
    pub actions: Vec<Action>,
}

/// How a block is, as a person needs to know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Another host's, known here only from an older version. It must be
    /// reconnected or removed by hand.
    Unmatched {
        /// What that host was called.
        host_name: String,
    },
    /// This client may not see it.
    Unseen,
    /// It is closing, unless that is undone before then.
    Closing(Stamp),
    /// It can't be used now.
    Down(Open<DownWhy>),
    /// It was never started.
    NotStarted,
    /// It is starting.
    Starting,
    /// It runs, and does this.
    Running(Open<Activity>),
    /// It was asked to stop.
    Stopping,
    /// It is over.
    Ended(Option<Outcome>),
    /// Nobody holds it, and it may still run.
    Lost,
}

/// Something a person can do about a block, whoever made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Undo its close.
    UndoClose,
    /// Answer its question.
    Answer,
    /// Type into it.
    Type,
    /// Start it again.
    RunAgain,
    /// Put the block it really is in its spot.
    Reconnect,
    /// Name it.
    Rename,
    /// Put it somewhere else.
    Move,
    /// Close it.
    Close,
}

/// The card of one block. One this client has no record of gets a card too,
/// because its spot is still there.
#[must_use]
pub fn card(view: &SessionView, key: BlockKey) -> Card {
    let (Some(block), Some(live)) = (view.block(key), view.live_of(key)) else {
        return Card {
            block: key,
            title: HIDDEN.to_owned(),
            made_by: String::new(),
            number: None,
            state: State::Unseen,
            note: None,
            started_by: UNKNOWN.to_owned(),
            actions: Vec::new(),
        };
    };
    let state = state(view, block, live);
    let made_by = &block.made_by;
    Card {
        block: key,
        title: title_of(block, live),
        made_by: format!("{} / {}", made_by.creator, made_by.flavor),
        number: Some(block.alias.to_string()),
        note: note(live, &state),
        started_by: name_of(view, &block.started_by),
        actions: actions(block, live, &state),
        state,
    }
}

const UNKNOWN: &str = "unknown";
const HIDDEN: &str = "Hidden block";

/// What to call a block: its name, else what it calls itself, else its
/// flavor. For showing only; never send it back as a name.
#[must_use]
pub fn title(view: &SessionView, key: BlockKey) -> String {
    let row = view.block(key).zip(view.live_of(key));
    row.map_or_else(|| HIDDEN.to_owned(), |(block, live)| title_of(block, live))
}

fn title_of(block: &Block, live: &Live) -> String {
    let given = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty());
    let says = live.status.as_ref().and_then(|status| given(&status.title));
    let made = || block.made_by.flavor.to_string();
    given(&block.name).or(says).unwrap_or_else(made)
}

/// Why it is down matters more than what it last said. But one that is over
/// needs no creator, and what it said is why it ended.
fn note(live: &Live, state: &State) -> Option<String> {
    let said = || live.status.as_ref()?.note.clone();
    let down = live.down.as_ref();
    let is_over = matches!(state, State::Ended(_));
    let away = Open::Known(DownWhy::CreatorAway);
    let first = said().filter(|_| is_over && down.is_some_and(|down| down.why == away));
    first.or_else(|| down?.note.clone()).or_else(said)
}

fn state(view: &SessionView, block: &Block, live: &Live) -> State {
    if let Some(close) = view.closing(block.key) {
        return State::Closing(close.until);
    }
    if let Home::Unmatched { host_name, .. } = &block.home {
        let host_name = host_name.clone();
        return State::Unmatched { host_name };
    }
    let over = block.run.as_deref().filter(|run| is_over(run));
    if let Some(run) = over {
        let outcome = run.outcome.as_ref().and_then(Open::known);
        return State::Ended(outcome.cloned());
    }
    if let Some(Down { why, .. }) = &live.down {
        return State::Down(why.clone());
    }
    let activity = live.status.as_ref().map(|status| status.activity.clone());
    let activity = activity.unwrap_or(Open::Known(Activity::Unknown));
    match block.run.as_deref().map(|run| run.state) {
        None => State::NotStarted,
        Some(RunState::Starting) => State::Starting,
        Some(RunState::Stopping) => State::Stopping,
        Some(RunState::Lost) => State::Lost,
        Some(_) => State::Running(activity),
    }
}

const fn is_over(run: &Run) -> bool {
    !run.state.may_be_running()
}

fn actions(block: &Block, live: &Live, state: &State) -> Vec<Action> {
    if matches!(state, State::Closing(_)) {
        return vec![Action::UndoClose];
    }
    // A newer build marked it as needing something: show it and close it.
    if unknown_needs(&block.needs).next().is_some() {
        return vec![Action::Close];
    }
    let mut out = Vec::new();
    let up = live.down.is_none();
    if up && live.asks.iter().any(|ask| ask.takes_answer(true)) {
        out.push(Action::Answer);
    }
    if block.facts.controllable && matches!(state, State::Running(_)) {
        out.push(Action::Type);
    }
    let idle = matches!(state, State::Ended(_) | State::NotStarted);
    // The server starts a creator that is away, or says that a person has to.
    let away = Open::Known(DownWhy::CreatorAway);
    let may_come = live.down.as_ref().is_none_or(|down| down.why == away);
    if may_come && block.facts.can_run_again && idle {
        out.push(Action::RunAgain);
    }
    if matches!(state, State::Unmatched { .. }) {
        out.push(Action::Reconnect);
    }
    out.push(Action::Rename);
    if block.facts.placeable {
        out.push(Action::Move);
    }
    out.push(Action::Close);
    out
}

/// Someone, as people call them, and whether phux only heard it.
fn name_of(view: &SessionView, who: &Kept<Attribution>) -> String {
    let name = named(view, who);
    if who.evidence == Open::Known(Evidence::Unconfirmed) && name != UNKNOWN {
        return format!("{name} (not confirmed)");
    }
    name
}

fn named(view: &SessionView, who: &Attribution) -> String {
    let label = || who.label.clone();
    let Open::Known(party) = &who.party else {
        return label().unwrap_or_else(|| UNKNOWN.to_owned());
    };
    match party {
        Party::Principal(Open::Known(PrincipalId::Owner)) => {
            label().unwrap_or_else(|| "you".to_owned())
        }
        Party::Principal(Open::Known(PrincipalId::Credential(name))) => {
            label().unwrap_or_else(|| name.clone())
        }
        Party::Principal(Open::Known(PrincipalId::System)) => "phux".to_owned(),
        // Its name now, while it is here; the one it had, once it is gone.
        Party::Block(other) => {
            let here = view.local(*other);
            let row = here.map(|key| title(view, key));
            row.or_else(label)
                .unwrap_or_else(|| "another block".to_owned())
        }
        Party::Outside { id, .. } => label().unwrap_or_else(|| id.to_string()),
        Party::Principal(Open::Unknown(_)) | Party::Unknown => {
            label().unwrap_or_else(|| UNKNOWN.to_owned())
        }
    }
}

impl State {
    /// The same in a word or two.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Unmatched { host_name } => format!("not connected to {host_name}"),
            Self::Unseen => "you may not see this".to_owned(),
            Self::Closing(_) => "closing".to_owned(),
            Self::Down(why) => down(why).to_owned(),
            Self::NotStarted => "not started".to_owned(),
            Self::Starting => "starting".to_owned(),
            Self::Running(activity) => doing(activity).to_owned(),
            Self::Stopping => "stopping".to_owned(),
            Self::Ended(outcome) => ended(outcome.as_ref()),
            Self::Lost => "lost; it may still be running".to_owned(),
        }
    }
}

const fn down(why: &Open<DownWhy>) -> &'static str {
    match why {
        Open::Known(DownWhy::NotInstalled) => "its creator is not installed",
        Open::Known(DownWhy::CreatorAway) => "its creator is not running",
        Open::Known(DownWhy::Overloaded) => "its creator fell behind",
        Open::Known(DownWhy::HostUnreachable) => "its host can't be reached",
        Open::Unknown(_) => "not available",
    }
}

const fn doing(activity: &Open<Activity>) -> &'static str {
    match activity {
        Open::Known(Activity::Idle) => "idle",
        Open::Known(Activity::Working) => "working",
        Open::Known(Activity::NeedsYou) => "needs you",
        Open::Known(Activity::Done) => "done",
        Open::Known(Activity::Unknown) | Open::Unknown(_) => "running",
    }
}

fn ended(outcome: Option<&Outcome>) -> String {
    match outcome {
        Some(Outcome::Exited { code: 0 } | Outcome::Finished { ok: true }) => "ended".to_owned(),
        Some(Outcome::Exited { code }) => format!("ended with code {code}"),
        Some(Outcome::Signaled { signal }) => format!("ended by signal {signal}"),
        Some(Outcome::Finished { ok: false }) => "failed".to_owned(),
        Some(Outcome::NotStarted { stage, .. }) => format!("could not start: {stage}"),
        Some(Outcome::Unobserved) | None => "ended, nobody saw how".to_owned(),
    }
}

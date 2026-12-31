//! [`BlockRow`]: a block as JSON, the same wherever one appears.

use phux_client_core::blocks::{Activity, SessionView, State, Status, card};
use phux_core::PrincipalId;
use phux_core::block::{
    ActsFor, Attribution, Block, BlockKey, BlockRef, Home, Notices, Open, Outcome, OutsideKind,
    Party, Why,
};
use phux_protocol::v2::terminal::Detail;
use phux_protocol::v2::words::Place;
use schemars::JsonSchema;
use serde::{Deserialize as _, Serialize};

/// One block. Every command and tool that shows one writes this, and leaves
/// out no field: one that does not apply is `null`.
///
/// A creator, flavor or reason this build does not know is written as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct BlockRow {
    /// Its key. It never changes and is never used again.
    pub id: String,
    /// Its short number, for typing: `@7`. It is only good on this host; the
    /// CLI puts the computer before it when that is another one.
    pub at: Option<String>,
    /// The key of the host it runs on, this one's too. Only absent when that
    /// is not known.
    pub host: Option<String>,
    /// Who made it, such as `phux.terminal`. Only absent for a block this
    /// caller may not see.
    pub creator: Option<String>,
    /// And as what, such as `shell`.
    pub flavor: Option<String>,
    /// The name someone gave it.
    pub name: Option<String>,
    /// What to call it: the name, else what it says of itself, else its
    /// flavor. It may change at any time; never use it to find the block.
    pub title: String,
    /// What runs in it at this moment, such as `vim`, where its creator says.
    pub program: Option<String>,
    /// The folder it is in.
    pub directory: Option<String>,
    /// `not_started`, `starting`, `running`, `stopping`, `ended`, `lost`,
    /// `down`, `closing`, `unmatched`, or `no_access` for one this caller may
    /// not see. More words may be added.
    pub state: &'static str,
    /// What it is doing: `idle`, `working`, `needs_you` or `done`. More words
    /// may be added.
    pub activity: Option<&'static str>,
    /// How it ended, once it has.
    pub outcome: Option<RowOutcome>,
    /// One plain line about its state.
    pub note: Option<String>,
    /// Whether it can be told things and can ask.
    pub converses: bool,
    /// Whether it waits for a person.
    pub needs_you: bool,
    /// What a person hears of it: `on`, `unread_only` or `off`. More words may
    /// be added.
    pub notices: &'static str,
    /// The key of its session.
    pub session: String,
    /// Where it is.
    pub place: Option<RowPlace>,
    /// The block it can be seen running in.
    pub runs_in: Option<RowRef>,
    /// Who opened it.
    pub started_by: Who,
    /// Whose work it does.
    pub acts_for: Who,
}

/// Another block, here or on another host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RowRef {
    /// Its key.
    pub block: String,
    /// The key of the host it runs on.
    pub host: String,
}

impl From<BlockRef> for RowRef {
    fn from(block: BlockRef) -> Self {
        Self {
            block: block.block.to_string(),
            host: block.host.to_string(),
        }
    }
}

/// How a block ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RowOutcome {
    /// `exited`, `signaled`, `finished`, `not_started`, or `unobserved` when
    /// nobody saw it. More words may be added.
    pub how: String,
    /// Whether it went well. `null` when that is not known.
    pub ok: Option<bool>,
    /// The code it exited with.
    pub code: Option<i32>,
    /// The signal that ended it.
    pub signal: Option<i32>,
}

/// Where a block is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RowPlace {
    /// In a tab.
    Tab {
        /// The tab's key.
        tab: String,
        /// Whether another block of its stack is in front of it for a client
        /// that chose none.
        behind: bool,
    },
    /// In no tab.
    Detached {
        /// Why: `not_placed`, `hidden`, `no_view`, `shown_with`, `popup`,
        /// `shown_on`. More words may be added.
        reason: String,
        /// The key of the block it is shown with.
        with: Option<String>,
    },
}

/// Someone who opened a block, or whose work it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Who {
    /// What they are.
    pub kind: WhoKind,
    /// The block, when it is one.
    pub block: Option<RowRef>,
    /// What they were called at the time.
    pub name: Option<String>,
    /// How phux knows. `issued`: by an identity of its own. `same_session`:
    /// a command run in that block, which may not be the agent there. Anything
    /// else is what someone said: `vouched` by the block's creator, `relayed`
    /// by another host, `imported` from an older version, or `unconfirmed`.
    /// More words may be added; take one you don't know as something said.
    pub evidence: Option<String>,
}

/// What a [`Who`] is. More words may be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WhoKind {
    /// The owner of this host.
    Owner,
    /// Someone with a credential of their own: a paired device, an agent, an
    /// automation.
    Credential,
    /// phux itself.
    Phux,
    /// A block.
    Block,
    /// A person only the block's creator knows.
    Person,
    /// An agent only the block's creator knows.
    Agent,
    /// A program only the block's creator knows.
    Program,
    /// Several people or agents together.
    Shared,
    /// Nobody knows.
    Unknown,
}

/// The row of a block. One this caller may not see has one too, because its
/// spot is in the tab all the same.
#[must_use]
pub fn row(view: &SessionView, key: BlockKey) -> BlockRow {
    let card = card(view, key);
    let block = view.block(key);
    let live = view.live_of(key);
    let made_by = block.map(|block| &block.made_by);
    let status = live.and_then(|live| live.status.as_ref());
    let (state, activity) = state(&card.state);
    BlockRow {
        id: key.to_string(),
        at: card.number,
        host: block.and_then(|block| match block.home {
            Home::Here => Some(view.host().to_string()),
            Home::On(host) => Some(host.to_string()),
            Home::Unmatched { .. } => None,
        }),
        creator: made_by.map(|made_by| made_by.creator.to_string()),
        flavor: made_by.map(|made_by| made_by.flavor.to_string()),
        name: block.and_then(|block| block.name.clone()),
        title: card.title,
        program: status.and_then(program),
        directory: status.and_then(|status| status.directory.clone()),
        state,
        activity,
        outcome: block.and_then(outcome),
        note: card.note,
        converses: block.is_some_and(|block| block.facts.converses),
        needs_you: live.is_some_and(phux_client_core::blocks::Live::needs_you),
        notices: block.map_or("on", |block| heard(&block.notices)),
        session: view.session().key.to_string(),
        place: place(view, key),
        runs_in: block.and_then(|block| Some(block.runs_in?.into())),
        started_by: block.map_or(Who::UNKNOWN, |block| who(&block.started_by)),
        acts_for: match block.map(|block| &block.acts_for) {
            Some(Open::Known(ActsFor::One(one))) => who(one),
            Some(Open::Known(ActsFor::Shared)) => Who {
                kind: WhoKind::Shared,
                ..Who::UNKNOWN
            },
            _ => Who::UNKNOWN,
        },
    }
}

/// A creator that has a program in front says so in the words of the terminal.
fn program(status: &Status) -> Option<String> {
    let detail = Detail::deserialize(status.detail.as_ref()?).ok()?;
    let occupant = detail.occupant?;
    Some(occupant.script.unwrap_or(occupant.foreground))
}

/// What a person hears of a block, as JSON has it. What a newer build made of
/// it is heard, as nothing says otherwise here.
#[must_use]
pub const fn heard(notices: &Open<Notices>) -> &'static str {
    match notices.known() {
        Some(Notices::UnreadOnly) => "unread_only",
        Some(Notices::Off) => "off",
        Some(Notices::On) | None => "on",
    }
}

const fn state(state: &State) -> (&'static str, Option<&'static str>) {
    let word = match state {
        State::Unmatched { .. } => "unmatched",
        State::Unseen => "no_access",
        State::Closing(_) => "closing",
        State::Down(_) => "down",
        State::NotStarted => "not_started",
        State::Starting => "starting",
        State::Running(activity) => return ("running", doing(activity)),
        State::Stopping => "stopping",
        State::Ended(_) => "ended",
        State::Lost => "lost",
    };
    (word, None)
}

fn outcome(block: &Block) -> Option<RowOutcome> {
    let outcome = block.run.as_ref()?.outcome.as_ref()?;
    let (ok, code, signal) = match outcome {
        Open::Known(Outcome::Exited { code }) => (Some(*code == 0), Some(*code), None),
        Open::Known(Outcome::Signaled { signal }) => (Some(false), None, Some(*signal)),
        Open::Known(Outcome::Finished { ok }) => (Some(*ok), None, None),
        Open::Known(Outcome::NotStarted { .. }) => (Some(false), None, None),
        Open::Known(Outcome::Unobserved) | Open::Unknown(_) => (None, None, None),
    };
    Some(RowOutcome {
        how: word(outcome),
        ok,
        code,
        signal,
    })
}

const fn doing(activity: &Open<Activity>) -> Option<&'static str> {
    match activity {
        Open::Known(Activity::Idle) => Some("idle"),
        Open::Known(Activity::Working) => Some("working"),
        Open::Known(Activity::NeedsYou) => Some("needs_you"),
        Open::Known(Activity::Done) => Some("done"),
        Open::Known(Activity::Unknown) | Open::Unknown(_) => None,
    }
}

fn place(view: &SessionView, key: BlockKey) -> Option<RowPlace> {
    if let Some(tab) = view.tab_of(key) {
        let stack = view.tab(tab)?.layout.stack_of(key)?;
        return Some(RowPlace::Tab {
            tab: tab.to_string(),
            behind: stack.default_front() != key,
        });
    }
    let detached = view.block(key)?.detached.as_ref()?;
    let with = match &detached.why {
        Open::Known(Why::ShownWith { block }) => Some(block.to_string()),
        _ => None,
    };
    let reason = word(&detached.why);
    Some(RowPlace::Detached { reason, with })
}

/// A choice's own word, also one of a newer build.
fn word<T: Serialize>(choice: &Open<T>) -> String {
    let value = serde_json::to_value(choice).unwrap_or_default();
    let tag = value.as_object().and_then(|fields| fields.keys().next());
    let tag = tag.map(String::as_str).or_else(|| value.as_str());
    tag.unwrap_or("unknown").to_owned()
}

impl Who {
    const UNKNOWN: Self = Self {
        kind: WhoKind::Unknown,
        block: None,
        name: None,
        evidence: None,
    };
}

fn who(who: &Attribution) -> Who {
    let kind = match &who.party {
        Open::Known(Party::Principal(Open::Known(principal))) => match principal {
            PrincipalId::Owner => WhoKind::Owner,
            PrincipalId::Credential(_) => WhoKind::Credential,
            PrincipalId::System => WhoKind::Phux,
        },
        Open::Known(Party::Block(_)) => WhoKind::Block,
        Open::Known(Party::Outside { kind, .. }) => match kind {
            Open::Known(OutsideKind::Person) => WhoKind::Person,
            Open::Known(OutsideKind::Agent) => WhoKind::Agent,
            Open::Known(OutsideKind::Program) => WhoKind::Program,
            Open::Unknown(_) => WhoKind::Unknown,
        },
        _ => WhoKind::Unknown,
    };
    let block = match &who.party {
        Open::Known(Party::Block(block)) => Some((*block).into()),
        _ => None,
    };
    let named = match &who.party {
        Open::Known(Party::Principal(Open::Known(PrincipalId::Credential(name)))) => {
            Some(name.clone())
        }
        _ => None,
    };
    Who {
        kind,
        block,
        name: who.label.clone().or(named),
        evidence: Some(word(&who.evidence)),
    }
}

/// Where a command put a block, in the words it was asked with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Placed {
    /// `right of self`.
    pub place: String,
    /// The key of the block that is about.
    pub of: Option<String>,
}

impl Placed {
    /// `place`, and the block its words were found to mean.
    #[must_use]
    pub fn new(place: &Place, of: Option<BlockKey>) -> Self {
        Self {
            place: place.to_string(),
            of: of.map(|of| of.to_string()),
        }
    }
}

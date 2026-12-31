//! The question a program asks with its title, and the answer that is typed
//! for it.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use phux_agent_session::asked::AskedPayload;
use phux_core::Stamp;
use phux_core::block::Open;
use phux_core::process::AgentInFront;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2::terminal::{AskRef, AskState, LAPSE_SECS, LINK_SECS, event_bytes};
use phux_resource::creator::{
    Activity, Answer, AnswerBy, AnswerVerdict, Ask, AskForm, AskId, AskOption, Input, InputAct,
    MAX_STATUS_TEXT_BYTES, Reply, WebLink,
};
use phux_resource::proc_query;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::time::{Duration, Instant};

use super::{EVENT, named, typing};
use crate::state::now_stamp;
use lost::Name;

/// Most bytes in an answer. No system lets a program read a shorter line.
const MOST_TYPED: usize = 1000;

/// Most answers a program may propose.
const MOST_PROPOSED: usize = 16;

/// Most questions of `phux ask` that are remembered when they are over.
const MOST_OVER: usize = 16;

/// What [`Question::open_named`] changed. `ask` of `None` is the same
/// question again: nothing is told.
#[derive(Debug)]
pub(super) struct Turn {
    /// The number it has.
    pub(super) revision: u64,
    pub(super) withdraw: Option<AskId>,
    pub(super) ask: Option<Ask>,
}

/// Who asked. An answer is typed only for an agent that asks with its title,
/// and never after a guess about who else may read it: a shell would run it as
/// a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum By {
    /// The program itself, with its title, and the agent that it is.
    Program(Option<AgentInFront>),
    /// A dialog of an agent, of which its hook told. It is answered in the
    /// block alone: Enter in a menu takes what is marked there, whatever was
    /// typed before.
    Dialog {
        /// None for one that phux knows by its session alone.
        agent: Option<AgentInFront>,
        /// The agent was seen to wait since. When it goes on, it has its answer.
        waits: bool,
    },
    /// `phux ask`, for whoever ran it, who reads the answer.
    Command,
}

impl Default for By {
    fn default() -> Self {
        Self::Program(None)
    }
}

/// What the answer to a question with a name may be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    /// One of what is proposed, or other words.
    One,
    /// One or more of what is proposed.
    Many,
    /// Whether this page may be opened.
    Link(WebLink),
}

/// What a program asks now, if anything.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Question {
    open: Option<Ask>,
    /// How the program asked it.
    said: Option<AskedPayload>,
    by: By,
    /// The one that was open in the server process before, which the engine may
    /// find once more.
    #[serde(skip)]
    before: Option<AskedPayload>,
    /// The number of the last one. It only grows, since a question that was
    /// settled is asked again only under a higher one.
    asked: u64,
    /// Those of `phux ask` that are over, the newest last.
    over: VecDeque<Over>,
    /// Those of the runs before.
    lost: Vec<Name>,
    /// Told when [`Self::names`] are others.
    #[serde(skip)]
    pub(super) renamed: Arc<Notify>,
    /// Whoever asked what is open said that it waits, and when it last did. The
    /// next server process gives it the whole time again.
    is_waited: bool,
    #[serde(skip)]
    heard: Instant,
    /// Something looks whether it still says so.
    #[serde(skip)]
    pub(super) is_watched: bool,
}

impl Default for Question {
    /// For a program that starts. Those that ran in its block before may have
    /// asked under the same id, so it counts from the clock, which is ahead of
    /// them.
    fn default() -> Self {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        Self {
            open: None,
            said: None,
            by: By::default(),
            before: None,
            asked: u64::try_from(now.as_millis()).unwrap_or_default(),
            over: VecDeque::new(),
            lost: Vec::new(),
            renamed: Arc::default(),
            is_waited: false,
            heard: Instant::now(),
            is_watched: false,
        }
    }
}

/// A question of `phux ask` that is over.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Over {
    id: AskId,
    revision: u64,
    state: AskState,
}

impl Question {
    /// What was carried here from the server process before.
    pub(super) fn goes_on(mut self) -> Self {
        // The server before may be too old to have stored the names.
        self.renamed.notify_one();
        self.end_if_over();
        let before = self.said.clone().filter(|_| self.open.is_some());
        Self { before, ..self }
    }

    pub(super) const fn open(&self) -> Option<&Ask> {
        self.open.as_ref()
    }

    /// The program asks this now, and nothing else any more. `agent` is what
    /// has the terminal meanwhile. Gives what is over and what is open. A
    /// question of `phux ask` stays, as whoever asked it still waits.
    pub(super) fn asks(
        &mut self,
        asked: Option<AskedPayload>,
        agent: Option<AgentInFront>,
    ) -> (Option<AskId>, Option<Ask>) {
        if self
            .before
            .take()
            .is_some_and(|before| asked == Some(before))
        {
            return (None, None);
        }
        self.end_if_over();
        if self.is_waited_for() {
            return (None, None);
        }
        self.asked += 1;
        self.said.clone_from(&asked);
        let ask = asked.and_then(|asked| ask_of(asked, self.asked));
        // No client offers what `answer` would refuse.
        let ask = ask.map(|ask| Ask {
            answerable: agent.is_some(),
            ..ask
        });
        let had = self.close();
        self.by = By::Program(agent);
        self.open.clone_from(&ask);
        (had, ask)
    }

    /// Whether what is open is a question of `phux ask`.
    const fn is_waited_for(&self) -> bool {
        self.open.is_some() && matches!(self.by, By::Command)
    }

    /// The server shows a question no more once its time is over.
    fn end_if_over(&mut self) {
        let until = self.open.as_ref().and_then(|ask| ask.until);
        if until.is_some_and(|until| until <= now_stamp()) {
            self.close();
        }
    }

    /// Open `asked` under `id`. The same id while it is open replaces that
    /// question. Anything else that was open is withdrawn: the last question
    /// wins, as a title does. Only a dialog does not take the place of a
    /// question of `phux ask`.
    pub(super) fn open_named(
        &mut self,
        id: &str,
        asked: AskedPayload,
        kind: Kind,
        by: By,
    ) -> Result<Turn, String> {
        let id = AskId::new(id).map_err(|why| why.to_string())?;
        self.end_if_over();
        if self.is_waited_for() && matches!(by, By::Dialog { .. }) {
            return Err("somebody waits for the answer to another question there".to_owned());
        }
        let mut fresh = named_ask(&id, asked, kind, self.asked + 1)?;
        fresh.answerable = !matches!(by, By::Dialog { .. });
        let is_command = |by| matches!(by, By::Command);
        if let Some(open) = &self.open
            && open.id == id
            && same_words(open, &fresh)
            && is_command(self.by) == is_command(by)
        {
            self.by = by;
            return Ok(Turn {
                revision: open.revision,
                withdraw: None,
                ask: None,
            });
        }
        self.asked += 1;
        let withdraw = self.close().filter(|had| *had != id);
        self.by = by;
        self.open = Some(fresh.clone());
        self.renamed.notify_one();
        Ok(Turn {
            revision: self.asked,
            withdraw,
            ask: Some(fresh),
        })
    }

    /// Nothing that is asked now is for a person any more.
    pub(super) fn close(&mut self) -> Option<AskId> {
        self.settle(AskState::Withdrawn)
    }

    /// The agent itself says that it goes on, or that it is over. Its hook tells
    /// of a dialog and never takes that back, so this ends it. Whoever ran
    /// `phux ask` still waits.
    pub(super) fn went_on(&mut self) -> Option<AskId> {
        matches!(self.by, By::Dialog { .. })
            .then(|| self.close())
            .flatten()
    }

    fn settle(&mut self, state: AskState) -> Option<AskId> {
        let ask = self.open.take()?;
        self.is_waited = false;
        if matches!(self.by, By::Command) {
            self.renamed.notify_one();
            if self.over.len() == MOST_OVER {
                self.over.pop_front();
            }
            self.over.push_back(Over {
                id: ask.id.clone(),
                revision: ask.revision,
                state,
            });
        }
        Some(ask.id)
    }

    /// What became of a question of `phux ask`.
    pub(super) fn state_of(&mut self, of: &AskRef) -> Option<AskState> {
        self.end_if_over();
        let is_it = |id: &AskId, revision: u64| {
            id.as_str() == of.id && of.revision.is_none_or(|of| of == revision)
        };
        let is_open = matches!(self.by, By::Command)
            && (self.open.as_ref()).is_some_and(|ask| is_it(&ask.id, ask.revision));
        if is_open {
            return Some(AskState::Open);
        }
        let mut over = self.over.iter().rev();
        let over = over.find(|over| is_it(&over.id, over.revision));
        over.map(|over| over.state.clone())
    }

    /// Whoever asked it does not wait any more.
    pub(super) fn take_back(&mut self, of: &AskRef) -> Option<AskId> {
        self.state_of(of)
            .filter(|state| *state == AskState::Open)
            .and_then(|_| self.close())
    }

    /// Whoever asked `of` says that it waits, or that it does not any more.
    pub(super) fn hears(&mut self, of: &AskRef) {
        if let Some(waits) = of.waits
            && self.state_of(of) == Some(AskState::Open)
        {
            self.is_waited = waits;
            self.heard = Instant::now();
        }
    }

    /// When what is open is taken back, unless whoever asked says again that it
    /// waits.
    pub(super) fn lapses(&self) -> Option<Instant> {
        let until = self.heard + Duration::from_secs(LAPSE_SECS);
        self.is_waited.then_some(until)
    }

    /// Take it back if whoever asked is gone.
    pub(super) fn lapse(&mut self) -> Option<AskId> {
        let is_due = self.lapses().is_some_and(|until| until <= Instant::now());
        is_due.then(|| self.close()).flatten()
    }

    /// The agent does this now. A dialog is over when it goes on, however it
    /// got its answer. That it is idle is only a guess of what its screen shows,
    /// and a dialog may still wait there.
    pub(super) fn agent_is(&mut self, activity: Activity) -> Option<AskId> {
        let By::Dialog { waits, .. } = &mut self.by else {
            return None;
        };
        match activity {
            Activity::NeedsYou => *waits = true,
            Activity::Unknown | Activity::Idle => {}
            _ if *waits => return self.close(),
            _ => {}
        }
        None
    }

    /// The agent itself says that it does this now. Then being idle is no guess:
    /// a dialog that it waited with was refused.
    pub(super) fn agent_says(&mut self, activity: Activity) -> Option<AskId> {
        match (self.by, activity) {
            (By::Dialog { waits: true, .. }, Activity::Idle) => self.close(),
            _ => self.agent_is(activity),
        }
    }

    /// Withdraw what an agent asked that has ended, since nobody reads the
    /// answer.
    pub(super) fn close_if_gone(&mut self) -> Option<AskId> {
        let (By::Program(Some(agent))
        | By::Dialog {
            agent: Some(agent), ..
        }) = self.by
        else {
            return None;
        };
        let is_there = proc_query::process_start_time(agent.pgid) == Some(agent.started);
        if is_there { None } else { self.close() }
    }

    /// Keep an answer for whoever ran `phux ask`. For an agent that asked with
    /// its title, type it as a person would, if that very agent has the
    /// terminal, `front`, and reads keys.
    pub(super) fn answer(
        &mut self,
        answer: &Answer,
        typed: &typing::Queue,
        front: Option<AgentInFront>,
    ) -> AnswerVerdict {
        let asks = |ask: &Ask| (&ask.id, ask.revision) == (&answer.ask, answer.revision);
        if !self.open.as_ref().is_some_and(asks) {
            return AnswerVerdict::TooLate;
        }
        let text = match text_of(&answer.reply, self.open.as_ref()) {
            Ok(text) => text,
            Err(why) => return refused(why),
        };
        let by = match self.by {
            By::Program(by) => by,
            By::Dialog { .. } => return refused("the agent asks this in its pane; answer there"),
            By::Command => {
                self.settle(AskState::Answered { answer: text });
                return AnswerVerdict::Taken;
            }
        };
        let Some(by) = by else {
            return refused(
                "phux types an answer only for an agent it knows, and another program asked; \
                 answer in its terminal",
            );
        };
        if !front.is_some_and(|front| front.is_same(by) && front.reads_keys) {
            return refused(
                "the agent that asked does not read the keyboard now, so the answer was not typed",
            );
        }
        if typed.take(&input(&pasted(text))).is_some() {
            return refused("the program does not read what is typed");
        }
        self.open = None;
        match typed.take(&input(&entered())) {
            None => AnswerVerdict::Taken,
            Some(_) => AnswerVerdict::Unknown,
        }
    }
}

fn ask_of(asked: AskedPayload, number: u64) -> Option<Ask> {
    let id = AskId::new(number.to_string()).ok()?;
    named_ask(&id, asked, Kind::One, number).ok()
}

/// What stands for `question` in one line, and all of it when that line has not.
fn in_words(question: &str) -> (String, Option<String>) {
    let plain = |c: &char| !c.is_control();
    let words: Vec<_> = question.split_whitespace().collect();
    let mut title: String = words.join(" ").chars().filter(plain).collect();
    let is_cut = title.len() > MAX_STATUS_TEXT_BYTES;
    if is_cut {
        title.truncate(title.floor_char_boundary(MAX_STATUS_TEXT_BYTES - '…'.len_utf8()));
        title.push('…');
    }
    let body = (is_cut || question.trim().contains('\n')).then(|| {
        let whole = question.trim().chars();
        whole
            .filter(|c| plain(c) || matches!(c, '\n' | '\t'))
            .collect()
    });
    (title, body)
}

/// The same question a title opens, under an id the caller chose.
fn named_ask(id: &AskId, asked: AskedPayload, kind: Kind, revision: u64) -> Result<Ask, String> {
    let (title, body) = in_words(&asked.question);
    let proposed = asked.suggestions.into_iter();
    let proposed = proposed
        .filter(|text| is_one_line(text))
        .take(MOST_PROPOSED);
    let options: Vec<_> = proposed
        .enumerate()
        .map(|(n, label)| AskOption {
            id: n.to_string(),
            label,
            note: None,
        })
        .collect();
    let many = kind == Kind::Many;
    let link = match kind {
        Kind::Link(link) => Some(link),
        Kind::One | Kind::Many => None,
    };
    let form = if link.is_some() {
        AskForm::OpenLink
    } else if options.is_empty() {
        AskForm::Text { multiline: false }
    } else {
        AskForm::Choice {
            options,
            many,
            custom: !many,
        }
    };
    let until = link
        .is_some()
        .then(|| Stamp(now_stamp().0.saturating_add(LINK_SECS * 1000)));
    let ask = Ask {
        id: id.clone(),
        revision,
        title,
        body,
        form: Open::Known(form),
        open_in: link,
        answerable: true,
        answer_by: AnswerBy::Person,
        until,
        exact: true,
    };
    let is_fine = ask.check().map(|()| ask);
    is_fine.map_err(|why| format!("the question is {}", why.why))
}

/// Whether replacing would change nothing a person reads.
fn same_words(open: &Ask, fresh: &Ask) -> bool {
    let is_same = (&open.title, &open.body, &open.form) == (&fresh.title, &fresh.body, &fresh.form);
    is_same && open.open_in == fresh.open_in
}

/// Whether it can be typed and entered as it is.
fn is_one_line(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MOST_TYPED && !text.chars().any(char::is_control)
}

/// What an answer says in words: a line, or one for each of several choices.
fn text_of(reply: &Open<Reply>, ask: Option<&Ask>) -> Result<String, &'static str> {
    let text = match reply.known() {
        Some(
            Reply::Text(text)
            | Reply::Choice {
                custom: Some(text), ..
            },
        ) => Some(text.clone()),
        Some(Reply::Choice { chosen, .. }) => return labels_of(ask, chosen),
        Some(Reply::Confirm(yes)) => Some(if *yes { "yes" } else { "no" }.to_owned()),
        _ => None,
    };
    text.filter(|text| is_one_line(text))
        .ok_or("the answer is empty, too long or more than one line")
}

/// Those chosen, in the order they are offered. Each is one line, or it would
/// not have been.
fn labels_of(ask: Option<&Ask>, chosen: &BTreeSet<String>) -> Result<String, &'static str> {
    let options = match ask.and_then(|ask| ask.form.known()) {
        Some(AskForm::Choice { options, .. }) => options.as_slice(),
        _ => &[],
    };
    let taken = options.iter().filter(|option| chosen.contains(&option.id));
    let labels: Vec<_> = taken.map(|option| option.label.as_str()).collect();
    if labels.is_empty() {
        return Err("the answer has none of the choices");
    }
    Ok(labels.join("\n"))
}

const fn pasted(text: String) -> InputEvent {
    InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: text.into_bytes(),
    })
}

pub(super) const fn entered() -> InputEvent {
    InputEvent::Key(KeyEvent {
        action: KeyAction::Press,
        key: PhysicalKey::Enter,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: None,
        unshifted_codepoint: None,
    })
}

fn input(event: &InputEvent) -> Input {
    Input {
        format: named(EVENT),
        body: event_bytes(event).into(),
        act: InputAct::Program,
        operation: None,
        quiet_ms: None,
        for_reader: None,
    }
}

fn refused(why: &str) -> AnswerVerdict {
    AnswerVerdict::Refused {
        why: why.to_owned(),
    }
}

pub(super) mod lost;
#[cfg(test)]
mod tests;

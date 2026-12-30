//! What a session knows of the talk with its agent: how it looks now, what is
//! asked, and the line to the agent while there is one.

use phux_core::block::BlockKey;
use phux_protocol::v2::talk::{Change, Chunk, Cut, Phase, State, TALK};
use phux_resource::creator::{self, AskId, BlockPort, CutWhy, StreamWriter};
use phux_talk::{Question, Talk};
use serde::Serialize;
use tokio::time::Instant;

use super::super::terminal::named;

/// See the [module](self). `S` says where an agent is found.
#[derive(Debug)]
pub(super) struct Talking<S> {
    /// The block that the agent runs in, while this is its newest session.
    pub(super) host: Option<BlockKey>,
    /// Someone looks at it.
    pub(super) is_watched: bool,
    /// The agent waits for a person, so what it asks is read though nobody looks.
    pub(super) is_asking: bool,
    pub(super) line: Option<Line<S>>,
    /// The last line was to a plugin's program, which only reads.
    pub(super) was_read: bool,
    /// How many lines there were.
    lines: u64,
    pub(super) questions: Questions,
    pub(super) search: Search,
    /// How many calls go on.
    calls: usize,
    /// When someone last looked at it or asked something of it.
    used: Instant,
    /// As viewers have it. What changes is told while there are any.
    picture: Cut,
    out: StreamWriter,
}

/// Whether the agent is looked for.
#[derive(Debug, Default)]
pub(super) struct Search {
    /// It was not in front the last time.
    pub(super) is_unsure: bool,
    /// It is about to be looked for.
    pub(super) is_due: bool,
    /// It is looked for again and again.
    pub(super) goes_on: bool,
}

/// The line to an agent.
#[derive(Debug)]
pub(super) struct Line<S> {
    pub(super) number: u64,
    pub(super) service: S,
    pub(super) talk: Talk,
}

impl<S> Talking<S> {
    pub(super) fn new(port: BlockPort, out: StreamWriter) -> Self {
        Self {
            host: None,
            is_watched: false,
            is_asking: false,
            line: None,
            was_read: false,
            lines: 0,
            questions: Questions::new(port),
            search: Search::default(),
            calls: 0,
            used: Instant::now(),
            picture: Cut::default(),
            out,
        }
    }

    /// A new line is there. Its number.
    pub(super) fn begins(&mut self, service: S, talk: Talk) -> u64 {
        self.lines += 1;
        self.used = Instant::now();
        self.line = Some(Line {
            number: self.lines,
            service,
            talk,
        });
        self.lines
    }

    /// Whether there is to be a line to the agent.
    pub(super) const fn is_wanted(&self) -> bool {
        self.is_watched || self.is_asking
    }

    pub(super) fn is_on(&self, number: u64) -> bool {
        self.line.as_ref().is_some_and(|line| line.number == number)
    }

    /// Hang up. What is asked can't be answered any more.
    pub(super) fn hangs_up(&mut self) {
        self.line = None;
        self.questions.are(Vec::new());
    }

    /// Hang up and forget what was said.
    pub(super) fn ends(&mut self) {
        self.hangs_up();
        self.was_read = false;
        self.starts_over(Cut::default());
    }

    /// Hang up, and say why to those who look.
    pub(super) fn is_away(&mut self, phase: Phase, why: String) {
        self.hangs_up();
        if !self.is_wanted() {
            return self.starts_over(Cut::default());
        }
        let state = State {
            phase,
            why: Some(why),
            busy: false,
            ..self.picture.state.clone()
        };
        if self.picture.state != state {
            self.changes(vec![Change::State(state)]);
        }
    }

    pub(super) const fn phase(&self) -> Phase {
        self.picture.state.phase
    }

    /// All of it is this now.
    pub(super) fn starts_over(&mut self, cut: Cut) {
        if self.picture == cut {
            return;
        }
        self.picture = cut;
        if self.is_watched
            && let Some(cut) = self.cut()
        {
            self.out.cut(CutWhy::Restarted, cut);
        }
    }

    pub(super) fn changes(&mut self, changes: Vec<Change>) {
        let chunk = Chunk { changes };
        // To those who come later it is in their picture.
        if self.is_watched
            && let Some(chunk) = json(&chunk)
        {
            self.out.write(chunk);
        }
        for change in chunk.changes {
            self.picture.take(change);
        }
    }

    /// The picture for one who looks from now on.
    pub(super) fn cut(&self) -> Option<creator::Cut> {
        Some(creator::Cut {
            format: named(TALK),
            size: None,
            after: self.out.seq(),
            leaves_out: false,
            body: json(&self.picture)?.into(),
        })
    }

    pub(super) fn watched(&mut self, is_watched: bool) {
        self.is_watched = is_watched;
        self.is_less_wanted();
    }

    /// The agent says that it waits for a person, or not any more.
    pub(super) fn asking(&mut self, is_asking: bool) {
        self.is_asking = is_asking;
        self.is_less_wanted();
    }

    fn is_less_wanted(&mut self) {
        self.used = Instant::now();
        if !self.is_wanted() && self.line.is_none() {
            self.starts_over(Cut::default());
        }
    }

    pub(super) const fn calls(&mut self) {
        self.calls += 1;
    }

    pub(super) fn called(&mut self) {
        self.calls -= 1;
        self.used = Instant::now();
    }

    /// Since when nobody looks, and nothing is asked by it or of it, or now.
    pub(super) fn idle_since(&self) -> Instant {
        if self.is_wanted() || self.calls > 0 {
            return Instant::now();
        }
        self.used
    }
}

/// It as JSON. That can't fail for what a talk is made of.
fn json(value: &impl Serialize) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(value);
    bytes
        .inspect_err(|why| tracing::error!(%why, "a talk can't be written"))
        .ok()
}

/// What an agent asks, as phux asks it.
#[derive(Debug)]
pub(super) struct Questions {
    port: BlockPort,
    /// The number of the last one. It only grows, as one that was settled is
    /// asked again only under a higher one.
    asked: u64,
    open: Vec<Open>,
}

#[derive(Debug)]
struct Open {
    question: Question,
    revision: u64,
    /// The agent took an answer, and may not have heard of that itself.
    is_answered: bool,
}

impl Questions {
    /// It counts from the clock, which is ahead of all that this block asked
    /// in the server process before.
    fn new(port: BlockPort) -> Self {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        Self {
            port,
            asked: u64::try_from(now.as_millis()).unwrap_or_default(),
            open: Vec::new(),
        }
    }

    /// These are asked now, and no other.
    pub(super) fn are(&mut self, now: Vec<Question>) {
        let port = &self.port;
        self.open.retain(|had| {
            let is_open = now.iter().any(|one| one.id == had.question.id);
            if !is_open && !had.is_answered {
                port.withdraw_ask(&had.question.id);
            }
            is_open
        });
        for question in now {
            self.is_asked(question);
        }
    }

    fn is_asked(&mut self, question: Question) {
        let mut open = self.open.iter_mut();
        let had = open.find(|had| had.question.id == question.id);
        if had.as_ref().is_some_and(|had| had.question == question) {
            return;
        }
        self.asked += 1;
        let one = Open {
            question: question.clone(),
            revision: self.asked,
            is_answered: false,
        };
        match had {
            Some(had) => *had = one,
            None => self.open.push(one),
        }
        self.port.ask(question.ask(self.asked));
    }

    /// Whether an answer to this is still wanted.
    pub(super) fn waits(&mut self, ask: &AskId, revision: u64) -> bool {
        self.find(ask, revision).is_some()
    }

    /// The agent has its answer.
    pub(super) fn is_answered(&mut self, ask: &AskId, revision: u64) {
        if let Some(one) = self.find(ask, revision) {
            one.is_answered = true;
            self.port.withdraw_ask(ask);
        }
    }

    fn find(&mut self, ask: &AskId, revision: u64) -> Option<&mut Open> {
        let mut open = self.open.iter_mut();
        open.find(|one| one.question.id == *ask && one.revision == revision && !one.is_answered)
    }
}

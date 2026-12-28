//! The next task by itself: the rules, without a server.
//!
//! A board that was told to starts the lowest open task while fewer blocks work
//! than its owner allowed. It starts only tasks as the owner has seen them: who
//! may write to the session may add one, and the agent works as the owner.

use std::collections::BTreeMap;

use phux_protocol::v2 as wire;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::board::{Board, State};

/// An agent that is idle or says that it finished for so long, with its task
/// open, went quiet. After as long a start has shown that it works.
const PATIENCE_MS: u64 = 120_000;

/// The switch of one mission. It is the board's own: a value of the session
/// could be written by who may not start anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Auto {
    pub(super) session: wire::SessionKey,
    /// Blocks at once, whoever started them.
    pub(super) most: u32,
    /// Why it starts no more.
    pub(super) stopped: Option<String>,
    /// The tasks that it may still start, as the owner saw them.
    seen: BTreeMap<u32, String>,
    /// Those that it started and that are not done.
    mine: BTreeMap<u32, Mine>,
    /// The last one, until it shows that it works.
    trying: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Mine {
    at: u64,
    /// Since when it is quiet.
    quiet: Option<u64>,
}

/// All that the rules know of a mission.
#[derive(Debug, Clone)]
pub(super) struct Look {
    pub(super) session: wire::SessionKey,
    pub(super) tasks: Vec<Seen>,
}

/// A task as it is now.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) number: u32,
    pub(super) state: State,
    /// The block that does it, as `@7`.
    pub(super) at: Option<String>,
    /// A block did it once, even if that has gone.
    pub(super) is_begun: bool,
    /// When something was said of it last.
    pub(super) said: Option<u64>,
    /// See [`Task::print`].
    pub(super) print: String,
}

impl Look {
    pub(super) fn at(board: &Board) -> Self {
        let mission = board.mission();
        let tasks = mission.tasks.iter().map(|(number, task)| Seen {
            number: *number,
            state: board.state(task),
            at: board.at(task),
            is_begun: task.block.is_some(),
            said: task.said.last().map(|said| said.at),
            print: task.print(),
        });
        Self {
            session: mission.at,
            tasks: tasks.collect(),
        }
    }

    /// Those that nobody has begun.
    pub(super) fn open(&self) -> impl Iterator<Item = &Seen> {
        let is_new = |task: &&Seen| task.state == State::Open && !task.is_begun;
        self.tasks.iter().filter(is_new)
    }

    /// Names all of these, so that who says yes to them says it to no other.
    pub(super) fn print(&self) -> String {
        let each = self
            .open()
            .map(|task| format!("{} {}\n", task.number, task.print));
        hex::encode(Sha256::digest(each.collect::<String>()))
    }
}

impl Seen {
    /// It has a block that may still do something.
    const fn is_at_work(&self) -> bool {
        !matches!(
            self.state,
            State::Open | State::Taken | State::Stopped | State::Done | State::Dropped
        )
    }

    const fn is_quiet(&self) -> bool {
        matches!(self.state, State::Idle | State::SaysDone)
    }
}

impl Mine {
    const fn new(at: u64) -> Self {
        Self { at, quiet: None }
    }

    /// What went wrong with it, if anything did.
    fn trouble(&self, task: &Seen, now: u64) -> Option<&'static str> {
        let is_over = |since: u64| now.saturating_sub(since) >= PATIENCE_MS;
        match task.state {
            // Its block goes with its program, unless that is kept.
            State::Stopped | State::Open if task.is_begun => Some("ended"),
            State::Open | State::Starting if is_over(self.at) => Some("did not start"),
            _ if self.quiet.is_some_and(is_over) => Some("went quiet"),
            _ => None,
        }
    }

    fn has_shown_work(&self, task: &Seen, now: u64) -> bool {
        let has_said = task.said.is_some_and(|at| at >= self.at);
        let is_long = now.saturating_sub(self.at) >= PATIENCE_MS;
        task.is_at_work() && !task.is_quiet() && (has_said || is_long)
    }
}

impl Auto {
    /// The owner says yes to all that is open there.
    pub(super) fn new(look: &Look, most: u32) -> Self {
        let seen = look.open().map(|task| (task.number, task.print.clone()));
        Self {
            session: look.session,
            most,
            stopped: None,
            seen: seen.collect(),
            mine: BTreeMap::new(),
            trying: None,
        }
    }

    /// What is left of it for the next server: that it was on, and no more.
    pub(super) fn after_a_restart(mut self) -> Self {
        self.stop("the server restarted".to_owned());
        self.seen.clear();
        self.mine.clear();
        self.trying = None;
        self
    }

    /// The owner added this task, with these words.
    pub(super) fn add(&mut self, task: u32, print: String) {
        self.seen.insert(task, print);
    }

    /// Start no more. The first reason stays.
    pub(super) fn stop(&mut self, why: String) {
        self.stopped.get_or_insert(why);
    }

    /// Go on from the switch that was there, on this board or another: what that
    /// started and what goes well is still looked after.
    pub(super) fn after(mut self, before: Self, look: &Look, now: u64) -> Self {
        self.mine = before.mine;
        self.mine.retain(|number, mine| {
            let mut tasks = look.tasks.iter();
            tasks.any(|task| task.number == *number && mine.trouble(task, now).is_none())
        });
        let mine = |number: &u32| self.mine.contains_key(number);
        self.trying = before.trying.filter(mine);
        self
    }

    /// Whether the owner has not seen it so.
    pub(super) fn is_new(&self, task: &Seen) -> bool {
        !self.may_start(task) && !self.mine.contains_key(&task.number)
    }

    /// Whether the owner saw it with these words.
    pub(super) fn may_start(&self, task: &Seen) -> bool {
        self.seen.get(&task.number) == Some(&task.print)
    }

    /// Those that it started and that go on.
    pub(super) fn going_on(&self, look: &Look) -> Vec<u32> {
        let mine = |task: &&Seen| task.is_at_work() && self.mine.contains_key(&task.number);
        let tasks = look.tasks.iter().filter(mine);
        tasks.map(|task| task.number).collect()
    }

    /// See what became of those that it started, and say which is next. That
    /// one counts as started, and is never started again.
    pub(super) fn next(&mut self, look: &Look, now: u64) -> Option<u32> {
        if self.stopped.is_none() {
            self.judge(look, now);
        }
        if self.stopped.is_some() || self.trying.is_some() {
            return None;
        }
        let at_work = look.tasks.iter().filter(|task| task.is_at_work()).count();
        if at_work >= usize::try_from(self.most).unwrap_or(usize::MAX) {
            return None;
        }
        let next = look.open().find(|task| self.may_start(task))?.number;
        self.seen.remove(&next);
        self.mine.insert(next, Mine::new(now));
        self.trying = Some(next);
        self.trying
    }

    /// It is done, or somebody else does it.
    pub(super) fn forget(&mut self, task: u32) {
        self.mine.remove(&task);
        self.trying = self.trying.filter(|one| *one != task);
    }

    fn judge(&mut self, look: &Look, now: u64) {
        for task in &look.tasks {
            // What was finished or dropped waits for the owner if it is opened again.
            if task.state != State::Open {
                self.seen.remove(&task.number);
            }
            let Some(mine) = self.mine.get_mut(&task.number) else {
                continue;
            };
            if matches!(task.state, State::Done | State::Dropped | State::Taken) {
                self.forget(task.number);
                continue;
            }
            mine.quiet = task.is_quiet().then(|| mine.quiet.unwrap_or(now));
            if let Some(what) = mine.trouble(task, now) {
                let at = task.at.as_ref().map_or_default(|at| format!(" ({at})"));
                self.stop(format!("task {} {what} and is not done{at}", task.number));
            } else if mine.has_shown_work(task, now) {
                self.trying = self.trying.filter(|one| *one != task.number);
            }
        }
    }
}

#[cfg(test)]
mod tests;

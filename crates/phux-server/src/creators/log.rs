//! A block's logs: the newest records of its runs in memory, and a place in
//! them for each viewer.
//!
//! What a viewer gets is in order, never twice, and never with a hole it is
//! not told of ([`Logs::read`]). A record can be missing because the creator
//! lost it or because there was no room for it. A viewer is told of both in
//! the same way, by the numbers that are missing.
//!
//! # What stays, and for how long
//!
//! - The logs of a run that ended can be read as long as the block is there,
//!   and while closing it can be undone. No clock deletes anything.
//! - All of a block's logs share [`MAX_BLOCK_LOG_BYTES`]. When that is full
//!   the oldest runs that ended go first, whole. The newest that ended stays
//!   until another has ended.
//! - So that this one and the run that goes on both fit, the logs of one run
//!   share half of it. Past that its own oldest records go, from its largest
//!   log.
//!
//! Whoever keeps a [`Logs`] drops it when the block is gone for good, or when
//! nothing about the block may be found any more
//! ([`News::Forget`](super::News::Forget)). What an agent is doing now is no
//! log but a [`Snapshot`](super::Snapshot).
//!
//! Who may write to a log, and whether it is declared, is checked before it
//! gets here. Nothing here waits or wakes anybody.

use std::collections::{BTreeMap, VecDeque};

use phux_core::block::{CreatorName, RunId};
use phux_core::{InstanceId, Stamp};
use phux_resource::creator::{LogCursor, LogStep, NewRecord, Refused, Tag};

mod one;
#[cfg(test)]
mod tests;

pub use one::LogKept;
use one::{After, Log};

/// Most bytes all logs of one block take together.
pub const MAX_BLOCK_LOG_BYTES: usize = 8 * 1024 * 1024;

/// The logs of one block.
#[derive(Debug)]
pub struct Logs {
    began: InstanceId,
    /// The oldest first. Only the last may still go on.
    runs: VecDeque<RunLogs>,
    /// The first and the last run that were dropped to make room.
    dropped: Option<(RunId, RunId)>,
    /// [`MAX_BLOCK_LOG_BYTES`], but in tests.
    room: usize,
}

#[derive(Debug)]
struct RunLogs {
    run: RunId,
    ended: bool,
    logs: BTreeMap<Tag, Log>,
}

/// What became of a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    /// It is in the log, under this number.
    As(u64),
    /// It was there already, by the creator's own number.
    Repeat,
}

/// What a viewer reads next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogRead {
    /// This, and it goes on from there.
    Step(LogStep, LogCursor),
    /// It has everything there is so far.
    Wait,
    /// Its run is one of these. It keeps what it shows, says what is missing,
    /// and goes on at the start of the next.
    Dropped(RunsDropped),
    /// Its place is in no log there is here. It clears what it shows and
    /// starts over from [`Logs::start`].
    StartOver,
}

/// Runs of which nothing can be read any more, because they were dropped to
/// make room. A viewer may have read some of it, or all, before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunsDropped {
    /// The first of them.
    pub from: RunId,
    /// The last of them. None between the two can be read.
    pub through: RunId,
    /// The oldest run that can be read, if there is one.
    pub next: Option<RunId>,
}

/// Everything about a block's logs that goes on in another server process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogsKept {
    /// The process that began them.
    pub began: InstanceId,
    /// The runs, the oldest first.
    pub runs: Vec<RunKept>,
    /// The first and the last run that were dropped to make room.
    pub dropped: Option<(RunId, RunId)>,
}

/// The logs of one run in [`LogsKept`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunKept {
    /// The run.
    pub run: RunId,
    /// Whether it is over.
    pub ended: bool,
    /// Its logs, by output.
    pub logs: BTreeMap<Tag, LogKept>,
}

impl RunLogs {
    const fn new(run: RunId) -> Self {
        Self {
            run,
            ended: false,
            logs: BTreeMap::new(),
        }
    }

    fn bytes(&self) -> usize {
        self.logs.values().map(Log::bytes).sum()
    }

    /// Drop the oldest of whatever has most, until no more than `room` is
    /// taken.
    fn shrink(&mut self, room: usize) {
        let mut bytes = self.bytes();
        while bytes > room
            && let Some(largest) = self.logs.values_mut().max_by_key(|log| log.bytes())
        {
            bytes -= largest.bytes();
            largest.drop_oldest();
            bytes += largest.bytes();
        }
    }
}

impl Logs {
    /// None yet, for a block in the server process `began`.
    #[must_use]
    pub const fn new(began: InstanceId) -> Self {
        Self {
            began,
            runs: VecDeque::new(),
            dropped: None,
            room: MAX_BLOCK_LOG_BYTES,
        }
    }

    /// `run` begins, and every one before it is over. Nothing happens when it
    /// began already.
    pub fn begin(&mut self, run: RunId) {
        let newest = self.newest_run();
        if newest.is_none_or(|newest| newest < run) {
            if let Some(last) = self.runs.back_mut() {
                last.ended = true;
            }
            self.runs.push_back(RunLogs::new(run));
            self.shrink();
        }
    }

    /// `run` is over: nothing is added to it any more, and every viewer
    /// learns that there is no more.
    pub fn end(&mut self, run: RunId) {
        if let Some(run) = self.runs.iter_mut().find(|held| held.run == run) {
            run.ended = true;
            self.shrink();
        }
    }

    /// Add what the creator `by` says in the log `output` of a run that goes
    /// on, unless it said it before.
    ///
    /// # Errors
    ///
    /// [`Refused`], and the log is as it was.
    pub fn add(
        &mut self,
        run: RunId,
        output: &Tag,
        record: NewRecord,
        by: &CreatorName,
        now: Stamp,
    ) -> Result<Added, Refused> {
        let going = self.runs.back_mut();
        let going = going.filter(|last| last.run == run && !last.ended);
        let going = going.ok_or_else(|| Refused::new("the run does not go on"))?;
        let added = if let Some(log) = going.logs.get_mut(output) {
            log.add(record, by, now)?
        } else {
            // One whose first record is refused has not begun.
            let mut log = Log::default();
            let added = log.add(record, by, now)?;
            going.logs.insert(output.clone(), log);
            added
        };
        self.shrink();
        Ok(added)
    }

    /// Make everything fit, in the order the module says.
    fn shrink(&mut self) {
        if let Some(last) = self.runs.back_mut() {
            last.shrink(self.room / 2);
        }
        let mut bytes: usize = self.runs.iter().map(RunLogs::bytes).sum();
        // The newest that ended is followed by none that has.
        while bytes > self.room
            && self.runs.get(1).is_some_and(|next| next.ended)
            && let Some(oldest) = self.runs.pop_front()
        {
            bytes -= oldest.bytes();
            let first = self.dropped.map_or(oldest.run, |(first, _)| first);
            self.dropped = Some((first, oldest.run));
        }
    }

    /// The newest run there ever was.
    fn newest_run(&self) -> Option<RunId> {
        let held = self.runs.back().map(|last| last.run);
        held.or_else(|| self.dropped.map(|(_, last)| last))
    }

    fn run(&self, run: RunId) -> Option<&RunLogs> {
        self.runs.iter().find(|held| held.run == run)
    }

    /// The highest number the creator gave a record in each log of `run`. A
    /// creator that comes back goes on after it, so it stays right in the
    /// server process that takes over, and when the record itself is dropped.
    #[must_use]
    pub fn sources(&self, run: RunId) -> BTreeMap<Tag, u64> {
        let logs = self.run(run).into_iter().flat_map(|held| &held.logs);
        logs.filter_map(|(output, log)| Some((output.clone(), log.source()?)))
            .collect()
    }

    /// The runs that can be read, the oldest first.
    pub fn runs(&self) -> impl Iterator<Item = RunId> {
        self.runs.iter().map(|held| held.run)
    }

    /// The runs that were dropped to make room. A viewer without a place
    /// learns of them before it begins with the oldest run there is.
    #[must_use]
    pub fn dropped(&self) -> Option<RunsDropped> {
        let next = self.runs().next();
        self.dropped.map(|(from, through)| RunsDropped {
            from,
            through,
            next,
        })
    }

    /// Where a viewer of `run` begins that has read nothing.
    #[must_use]
    pub const fn start(&self, run: RunId) -> LogCursor {
        LogCursor {
            run,
            began: self.began,
            after: 0,
        }
    }

    /// Where a viewer begins that wants the newest `count` records of a log
    /// only. What is older is no gap to it.
    #[must_use]
    pub fn newest(&self, run: RunId, output: &Tag, count: usize) -> LogCursor {
        let log = self.run(run).and_then(|held| held.logs.get(output));
        LogCursor {
            after: log.map_or(0, |log| log.before_newest(count)),
            ..self.start(run)
        }
    }

    /// What comes after `cursor` in the log `output`.
    #[must_use]
    pub fn read(&self, output: &Tag, cursor: LogCursor) -> LogRead {
        if cursor.began != self.began {
            return LogRead::StartOver;
        }
        let Some(held) = self.run(cursor.run) else {
            let from = cursor.run;
            let dropped = self.dropped();
            let its = dropped.filter(|all| (all.from..=all.through).contains(&from));
            return its.map_or(LogRead::StartOver, |all| {
                LogRead::Dropped(RunsDropped { from, ..all })
            });
        };
        let to = |after| LogCursor { after, ..cursor };
        let log = held.logs.get(output);
        // One nobody wrote to yet has no numbers.
        let empty = Log::default();
        match log.unwrap_or(&empty).after(cursor.after) {
            After::Record(record) => {
                let step = LogStep::Record(Box::new(record.clone()));
                LogRead::Step(step, to(record.seq))
            }
            After::Missing(last) => {
                let from = cursor.after + 1;
                LogRead::Step(LogStep::Gap { from, to: last }, to(last))
            }
            After::Nothing if held.ended => LogRead::Step(LogStep::End, cursor),
            After::Nothing => LogRead::Wait,
            After::Beyond => LogRead::StartOver,
        }
    }

    /// Everything, for the server process that takes over.
    #[must_use]
    pub fn keep(&self) -> LogsKept {
        let run = |held: &RunLogs| RunKept {
            run: held.run,
            ended: held.ended,
            logs: (held.logs.iter())
                .map(|(output, log)| (output.clone(), log.keep()))
                .collect(),
        };
        LogsKept {
            began: self.began,
            runs: self.runs.iter().map(run).collect(),
            dropped: self.dropped,
        }
    }

    /// The logs another server process kept. Every viewer's place in them is
    /// still good.
    ///
    /// # Errors
    ///
    /// [`Refused`] when they are none a block can have.
    pub fn from_kept(kept: LogsKept) -> Result<Self, Refused> {
        let mut logs = Self {
            dropped: kept.dropped,
            ..Self::new(kept.began)
        };
        for run in kept.runs {
            let newest = logs.newest_run();
            let before = logs.runs.back().is_none_or(|last| last.ended);
            if newest >= Some(run.run) || !before {
                return Err(Refused::new("the runs of kept logs don't follow"));
            }
            let own = run.logs.into_iter();
            let own = own.map(|(output, log)| Ok((output, Log::from_kept(log)?)));
            logs.runs.push_back(RunLogs {
                run: run.run,
                ended: run.ended,
                logs: own.collect::<Result<_, Refused>>()?,
            });
        }
        logs.shrink();
        Ok(logs)
    }
}

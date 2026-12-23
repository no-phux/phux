use std::collections::BTreeMap;
use std::error::Error;

use phux_core::block::{Claim, CreatorName, ExternalId, OutsideKind, Party};
use phux_resource::creator::{Body, MAX_RECORD_BYTES, MAX_RECORD_GAP};

use super::one::RECORD_COST;
use super::*;

mod slow_viewers;

const BEGAN: InstanceId = InstanceId::from_bytes([7; 16]);
const ONE: RunId = RunId::FIRST;

type Checked<T = ()> = Result<T, Box<dyn Error>>;

fn run(n: u64) -> RunId {
    RunId(n)
}

fn tag(text: &str) -> Checked<Tag> {
    Ok(Tag::new(text)?)
}

fn record(source: Option<u64>, body: impl Into<Body>) -> Checked<NewRecord> {
    Ok(NewRecord {
        kind: tag("message")?,
        at: None,
        source_seq: source,
        by: None,
        withheld: false,
        body: body.into(),
    })
}

/// A block's logs, and one creator that writes to one of them.
struct Desk {
    logs: Logs,
    events: Tag,
    creator: CreatorName,
}

impl Desk {
    fn new() -> Checked<Self> {
        let mut logs = Logs::new(BEGAN);
        logs.begin(ONE);
        Ok(Self {
            logs,
            events: tag("events")?,
            creator: CreatorName::new("pi.roam")?,
        })
    }

    fn give(&mut self, at: RunId, record: NewRecord) -> Result<Added, Refused> {
        self.logs
            .add(at, &self.events, record, &self.creator, Stamp(50))
    }

    fn add(&mut self, at: RunId, source: Option<u64>, body: impl Into<Body>) -> Checked<Added> {
        Ok(self.give(at, record(source, body)?)?)
    }

    /// `count` records of the largest size.
    fn fill(&mut self, at: RunId, count: usize) -> Checked {
        for _ in 0..count {
            self.add(at, None, vec![0; MAX_RECORD_BYTES])?;
        }
        Ok(())
    }

    /// What a viewer at `cursor` gets until it has everything.
    fn read_all(&self, cursor: &mut LogCursor) -> Checked<Vec<LogStep>> {
        let mut steps = Vec::new();
        loop {
            match self.logs.read(&self.events, *cursor) {
                LogRead::Step(LogStep::End, _) => {
                    steps.push(LogStep::End);
                    return Ok(steps);
                }
                LogRead::Step(step, next) => {
                    if next.after <= cursor.after {
                        return Err("it got nowhere".into());
                    }
                    *cursor = next;
                    steps.push(step);
                }
                LogRead::Wait => return Ok(steps),
                other => return Err(format!("{other:?}").into()),
            }
        }
    }

    fn read_run(&self, at: RunId) -> Checked<Vec<LogStep>> {
        self.read_all(&mut self.logs.start(at))
    }

    fn upgrade(&mut self) -> Checked {
        let room = self.logs.room;
        self.logs = Logs {
            room,
            ..Logs::from_kept(self.logs.keep())?
        };
        Ok(())
    }

    fn bytes(&self) -> usize {
        self.logs.runs.iter().map(RunLogs::bytes).sum()
    }
}

/// The last number in `steps`, when they have each once and in order from
/// the one after `after`.
fn covers(steps: &[LogStep], mut after: u64) -> Result<u64, String> {
    for step in steps {
        let (from, to) = match step {
            LogStep::Record(record) => (record.seq, record.seq),
            LogStep::Gap { from, to } => (*from, *to),
            LogStep::End => continue,
        };
        if from != after + 1 || to < from {
            return Err(format!("{from} to {to} after {after}"));
        }
        after = to;
    }
    Ok(after)
}

fn gaps(steps: &[LogStep]) -> Vec<(u64, u64)> {
    let gap = |step: &LogStep| match step {
        LogStep::Gap { from, to } => Some((*from, *to)),
        _ => None,
    };
    steps.iter().filter_map(gap).collect()
}

#[test]
fn a_repeated_source_number_is_stored_once() -> Checked {
    let mut desk = Desk::new()?;
    assert_eq!(desk.add(ONE, Some(1), "one")?, Added::As(1));
    assert_eq!(desk.add(ONE, Some(2), "two")?, Added::As(2));
    // It comes back and is not sure what arrived.
    desk.upgrade()?;
    let two = BTreeMap::from([(desk.events.clone(), 2)]);
    assert_eq!(desk.logs.sources(ONE), two);
    assert_eq!(desk.add(ONE, Some(1), "one")?, Added::Repeat);
    assert_eq!(desk.add(ONE, Some(2), "else")?, Added::Repeat);
    // One without a number takes none of the creator's.
    assert_eq!(desk.add(ONE, None, "aside")?, Added::As(3));
    assert_eq!(desk.add(ONE, Some(3), "three")?, Added::As(4));
    let bodies: Vec<_> = (desk.read_run(ONE)?.into_iter())
        .filter_map(|step| match step {
            LogStep::Record(record) => Some(record.body.to_vec()),
            _ => None,
        })
        .collect();
    assert_eq!(bodies, [&b"one"[..], b"two", b"aside", b"three"]);
    Ok(())
}

/// Also when the record itself had to go.
#[test]
fn a_repeat_of_a_dropped_record_is_a_repeat() -> Checked {
    let mut desk = Desk::new()?;
    desk.logs.room = 2 * RECORD_COST;
    desk.add(ONE, Some(1), vec![0; 999])?;
    assert_eq!(gaps(&desk.read_run(ONE)?), [(1, 1)]);
    desk.upgrade()?;
    assert_eq!(desk.add(ONE, Some(1), vec![0; 999])?, Added::Repeat);
    Ok(())
}

#[test]
fn what_the_creator_lost_is_a_gap() -> Checked {
    let mut desk = Desk::new()?;
    for source in [3, 4, 9] {
        desk.add(ONE, Some(source), "x")?;
    }
    let steps = desk.read_run(ONE)?;
    assert_eq!(gaps(&steps), [(1, 2), (5, 8)]);
    assert_eq!(covers(&steps, 0)?, 9);
    Ok(())
}

#[test]
fn a_place_in_another_log_starts_over() -> Checked {
    let mut desk = Desk::new()?;
    desk.add(ONE, None, "one")?;
    let here = desk.logs.start(ONE);
    let elsewhere = [
        LogCursor {
            run: run(2),
            ..here
        },
        LogCursor {
            began: InstanceId::from_bytes([8; 16]),
            ..here
        },
        LogCursor { after: 2, ..here },
        LogCursor {
            after: u64::MAX,
            ..here
        },
    ];
    for cursor in elsewhere {
        let read = desk.logs.read(&desk.events, cursor);
        assert_eq!(read, LogRead::StartOver, "{cursor:?}");
    }
    let read = desk.logs.read(&desk.events, here);
    assert!(matches!(read, LogRead::Step(..)));
    // One nobody wrote to is only empty.
    let read = |logs: &Logs| Checked::Ok(logs.read(&tag("other")?, here));
    assert_eq!(read(&desk.logs)?, LogRead::Wait);
    desk.logs.end(ONE);
    assert_eq!(read(&desk.logs)?, LogRead::Step(LogStep::End, here));
    Ok(())
}

#[test]
fn a_viewer_can_begin_with_the_newest() -> Checked {
    let mut desk = Desk::new()?;
    assert_eq!(desk.logs.newest(ONE, &desk.events, 2), desk.logs.start(ONE));
    for source in [1, 2, 5, 6] {
        desk.add(ONE, Some(source), "x")?;
    }
    // Between the second and the third something is missing, and that is said.
    for (count, steps) in [(0, 0), (1, 1), (2, 2), (3, 4), (99, 5)] {
        let mut cursor = desk.logs.newest(ONE, &desk.events, count);
        let after = cursor.after;
        let read = desk.read_all(&mut cursor)?;
        assert_eq!((covers(&read, after)?, read.len()), (6, steps));
    }
    Ok(())
}

#[test]
fn what_is_refused_changes_nothing() -> Checked {
    let mut desk = Desk::new()?;
    desk.add(ONE, Some(1), "one")?;
    let before = desk.logs.keep();
    let stranger = Claim {
        party: Party::Outside {
            creator: CreatorName::new("someone.else")?,
            kind: OutsideKind::Person.into(),
            id: ExternalId::new("x")?,
        },
        label: None,
    };
    let refused = [
        record(Some(0), "zero")?,
        record(Some(MAX_RECORD_GAP + 3), "a time, perhaps")?,
        record(Some(u64::MAX), "the last there is")?,
        record(Some(2), vec![0; MAX_RECORD_BYTES + 1])?,
        NewRecord {
            by: Some(stranger),
            ..record(Some(2), "from a stranger")?
        },
    ];
    for record in refused {
        assert!(desk.give(ONE, record.clone()).is_err(), "{record:?}");
        assert_eq!(desk.logs.keep(), before);
    }
    // Nor does one begin a log.
    let other = tag("other")?;
    let zero = record(Some(0), "zero")?;
    let refused = desk.logs.add(ONE, &other, zero, &desk.creator, Stamp(1));
    assert!(refused.is_err());
    assert_eq!(desk.logs.keep(), before);
    // The largest gap there may be.
    let far = MAX_RECORD_GAP + 2;
    assert_eq!(desk.add(ONE, Some(far), "far")?, Added::As(far));
    // A run that is over, was replaced or has not begun.
    assert!(desk.add(run(2), None, "early").is_err());
    desk.logs.begin(run(2));
    assert!(desk.add(ONE, None, "late").is_err());
    desk.logs.end(run(2));
    assert!(desk.add(run(2), None, "late").is_err());
    Ok(())
}

#[test]
fn a_record_is_never_from_the_future() -> Checked {
    let mut desk = Desk::new()?;
    for (at, kept) in [(Some(20), 20), (Some(99), 50), (None, 50)] {
        let record = NewRecord {
            at: at.map(Stamp),
            ..record(None, "x")?
        };
        desk.give(ONE, record)?;
        let steps = desk.read_run(ONE)?;
        let last = steps.last();
        assert!(
            matches!(last, Some(LogStep::Record(record)) if record.at == Stamp(kept)),
            "{last:?}"
        );
    }
    Ok(())
}

#[test]
fn a_part_of_something_large_does_not_keep_it() -> Checked {
    let mut desk = Desk::new()?;
    let large = bytes::Bytes::from(vec![5; 1024 * 1024]);
    desk.add(ONE, None, large.slice(10..20))?;
    // Nobody else has it, so it can be taken back whole.
    assert!(large.try_into_mut().is_ok());
    Ok(())
}

#[test]
fn the_running_run_drops_its_own_oldest_records() -> Checked {
    let mut desk = Desk::new()?;
    // 4 MiB hold 63 of them.
    desk.fill(ONE, 70)?;
    let steps = desk.read_run(ONE)?;
    assert_eq!(gaps(&steps), [(1, 7)]);
    assert_eq!(covers(&steps, 0)?, 70);
    // The next has as much room, and takes none from this one.
    desk.logs.begin(run(2));
    desk.fill(run(2), 70)?;
    assert_eq!(gaps(&desk.read_run(ONE)?), [(1, 7)]);
    assert_eq!(gaps(&desk.read_run(run(2))?), [(1, 7)]);
    assert!(desk.bytes() <= MAX_BLOCK_LOG_BYTES);
    Ok(())
}

/// The logs of one run share its half, and the one that says little keeps
/// what it said.
#[test]
fn the_largest_log_of_a_run_gives_way() -> Checked {
    let mut desk = Desk::new()?;
    let quiet = tag("quiet")?;
    let word = record(None, "one word")?;
    desk.logs.add(ONE, &quiet, word, &desk.creator, Stamp(1))?;
    desk.fill(ONE, 70)?;
    assert!(desk.bytes() <= MAX_BLOCK_LOG_BYTES / 2);
    let read = desk.logs.read(&quiet, desk.logs.start(ONE));
    assert!(
        matches!(read, LogRead::Step(LogStep::Record(_), _)),
        "{read:?}"
    );
    Ok(())
}

#[test]
fn the_oldest_ended_runs_go_whole_and_that_is_said() -> Checked {
    let mut desk = Desk::new()?;
    let old = desk.logs.start(ONE);
    for n in 1..=4 {
        desk.logs.begin(run(n));
        desk.fill(run(n), 30)?;
        desk.logs.end(run(n));
    }
    // Four times 30 fit into the 8 MiB.
    assert_eq!(desk.logs.runs().count(), 4);
    desk.logs.begin(run(5));
    desk.fill(run(5), 6)?;
    // 126 is all there is room for.
    assert_eq!(desk.logs.dropped(), None);
    desk.add(run(5), None, vec![0; MAX_RECORD_BYTES])?;
    let dropped = |through: u64| RunsDropped {
        from: ONE,
        through: run(through),
        next: Some(run(through + 1)),
    };
    assert_eq!(desk.logs.dropped(), Some(dropped(1)));
    desk.fill(run(5), 56)?;
    assert_eq!(desk.logs.dropped(), Some(dropped(2)));
    desk.upgrade()?;
    for at in [ONE, run(2)] {
        let cursor = LogCursor { run: at, ..old };
        let read = desk.logs.read(&desk.events, cursor);
        let its = RunsDropped {
            from: at,
            ..dropped(2)
        };
        assert_eq!(read, LogRead::Dropped(its));
    }
    // Those that are left are whole.
    for (at, count) in [(3, 30), (4, 30), (5, 63)] {
        let steps = desk.read_run(run(at))?;
        assert_eq!((gaps(&steps), covers(&steps, 0)?), (vec![], count));
    }
    // One from before the first there ever was is none of them.
    let before = desk.logs.start(RunId::ZERO);
    let read = desk.logs.read(&desk.events, before);
    assert_eq!(read, LogRead::StartOver);
    // One that was dropped does not come back.
    let before = desk.logs.keep();
    desk.logs.begin(ONE);
    assert_eq!(desk.logs.keep(), before);
    Ok(())
}

#[test]
fn the_newest_ended_run_stays_until_a_newer_one_ends() -> Checked {
    let mut desk = Desk::new()?;
    // Less room than any two runs need, however they share it.
    desk.logs.room = 4 * (MAX_RECORD_BYTES + 2 * RECORD_COST);
    desk.fill(ONE, 2)?;
    desk.logs.begin(run(2));
    desk.fill(run(2), 9)?;
    assert_eq!(desk.logs.runs().collect::<Vec<_>>(), [ONE, run(2)]);
    desk.logs.begin(run(3));
    desk.fill(run(3), 1)?;
    assert_eq!(desk.logs.runs().collect::<Vec<_>>(), [run(2), run(3)]);
    Ok(())
}

#[test]
fn kept_logs_that_can_not_be_are_refused() -> Checked {
    let mut desk = Desk::new()?;
    for at in [ONE, run(2)] {
        desk.logs.begin(at);
        desk.add(at, Some(1), "x")?;
        desk.add(at, Some(2), "x")?;
    }
    let good = desk.logs.keep();
    assert_eq!(Logs::from_kept(good.clone())?.keep(), good);
    let events = desk.events.clone();
    let harm = |change: &dyn Fn(&mut LogKept)| {
        let mut kept = good.clone();
        if let Some(log) = kept.runs[0].logs.get_mut(&events) {
            change(log);
        }
        kept
    };
    let mut broken = vec![
        harm(&|log| log.records.reverse()),
        harm(&|log| log.last = 1),
        harm(&|log| log.source = Some(1)),
        harm(&|log| log.records[0].seq = 0),
    ];
    let runs: [&dyn Fn(&mut LogsKept); 3] = [
        &|kept| kept.runs.reverse(),
        &|kept| kept.runs[0].ended = false,
        &|kept| kept.dropped = Some((ONE, ONE)),
    ];
    for change in runs {
        let mut kept = good.clone();
        change(&mut kept);
        broken.push(kept);
    }
    for kept in broken {
        assert!(Logs::from_kept(kept.clone()).is_err(), "{kept:?}");
    }
    // Records that were dropped are a gap, up to the very last.
    let kept = harm(&|log| log.records.clear());
    desk.logs = Logs::from_kept(kept)?;
    assert_eq!(gaps(&desk.read_run(ONE)?), [(1, 2)]);
    Ok(())
}

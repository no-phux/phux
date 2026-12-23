//! Viewers of every speed, and a creator that loses, repeats and starts over.

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;

use super::*;

#[derive(Debug, Clone)]
enum Do {
    /// The creator's next record, after losing some, of this many bytes.
    Say { lost: u64, bytes: usize },
    /// One without a number of its own.
    SayUnnumbered,
    /// The one from this many ago once more.
    Repeat(u64),
    /// A viewer reads this many steps.
    Read { viewer: usize, steps: usize },
    /// The run is over and the next begins.
    NextRun,
    /// Another server process takes over.
    Upgrade,
}

fn anything() -> impl Strategy<Value = Do> {
    let lost = prop_oneof![4 => Just(0), 1 => 1..5_u64];
    let bytes = prop_oneof![Just(9), Just(MAX_RECORD_BYTES)];
    prop_oneof![
        6 => (lost, bytes).prop_map(|(lost, bytes)| Do::Say { lost, bytes }),
        1 => Just(Do::SayUnnumbered),
        2 => (0..4_u64).prop_map(Do::Repeat),
        4 => (0..3_usize, 1..12_usize).prop_map(|(viewer, steps)| Do::Read { viewer, steps }),
        1 => Just(Do::NextRun),
        1 => Just(Do::Upgrade),
    ]
}

/// What was really said, and what each viewer was told.
#[derive(Default)]
struct Told {
    said: BTreeMap<(RunId, u64), Vec<u8>>,
    last: BTreeMap<RunId, u64>,
    source: u64,
}

impl Told {
    /// What a creator says now, and the number it must get.
    fn say(&mut self, at: RunId, lost: u64, body: Vec<u8>) -> Added {
        let number = self.last.entry(at).or_default();
        *number += lost + 1;
        self.said.insert((at, *number), body);
        Added::As(*number)
    }
}

/// One viewer that reads run after run.
struct Viewer {
    cursor: LogCursor,
    steps: Vec<LogStep>,
}

impl Viewer {
    /// Read one step. False when there is nothing more for now.
    fn read(&mut self, desk: &Desk, told: &Told) -> Result<bool, String> {
        let at = self.cursor.run;
        match desk.logs.read(&desk.events, self.cursor) {
            LogRead::Wait => return Ok(false),
            LogRead::StartOver => return Err("its place is lost".to_owned()),
            LogRead::Dropped(RunsDropped {
                from,
                through,
                next,
            }) => {
                let next = next.ok_or("nothing is left")?;
                if from != at
                    || through < at
                    || next <= through
                    || desk.logs.runs().any(|run| run <= through)
                {
                    return Err(format!("{at}: {through} and {next}"));
                }
                covers(&self.steps, 0)?;
                self.cursor = desk.logs.start(next);
                self.steps.clear();
            }
            LogRead::Step(LogStep::End, _) => {
                let last = told.last.get(&at).copied().unwrap_or(0);
                if covers(&self.steps, 0)? != last {
                    return Err(format!("{at} ends before {last}"));
                }
                self.cursor = desk.logs.start(at.next());
                self.steps.clear();
            }
            LogRead::Step(step, next) => {
                match &step {
                    LogStep::Record(record) if told.said[&(at, record.seq)] == record.body[..] => {}
                    // What it is told is gone is gone.
                    LogStep::Gap { from, to } if !is_held(desk, at, *from, *to) => {}
                    _ => return Err(format!("{at}: {step:?}")),
                }
                self.steps.push(step);
                self.cursor = next;
            }
        }
        Ok(true)
    }
}

/// Whether a record from `from` to `to` can still be read.
fn is_held(desk: &Desk, at: RunId, from: u64, to: u64) -> bool {
    let kept = desk.logs.keep();
    let run = kept.runs.into_iter().find(|held| held.run == at);
    let records = run.and_then(|mut run| run.logs.remove(&desk.events));
    records.is_some_and(|log| log.records.iter().any(|r| (from..=to).contains(&r.seq)))
}

fn play(all: Vec<Do>) -> Checked {
    let mut desk = Desk::new()?;
    // Three large ones for each of two runs.
    desk.logs.room = 6 * (MAX_RECORD_BYTES + 2 * RECORD_COST);
    let mut told = Told::default();
    let mut viewers = [(); 3].map(|()| Viewer {
        cursor: desk.logs.start(ONE),
        steps: Vec::new(),
    });
    let mut now = ONE;
    for what in all {
        match what {
            Do::Say { lost, bytes } => {
                told.source += lost + 1;
                let body = vec![u8::try_from(told.source % 251)?; bytes];
                let expected = told.say(now, lost, body.clone());
                assert_eq!(desk.add(now, Some(told.source), body)?, expected);
            }
            Do::SayUnnumbered => {
                let expected = told.say(now, 0, vec![1]);
                assert_eq!(desk.add(now, None, vec![1])?, expected);
            }
            Do::Repeat(ago) => {
                let again = told.source.checked_sub(ago).filter(|again| *again > 0);
                if let Some(again) = again {
                    assert_eq!(desk.add(now, Some(again), "again")?, Added::Repeat);
                }
            }
            Do::Read { viewer, steps } => {
                for _ in 0..steps {
                    if !viewers[viewer].read(&desk, &told)? {
                        break;
                    }
                }
            }
            Do::NextRun => {
                desk.logs.end(now);
                now = now.next();
                desk.logs.begin(now);
                told.source = 0;
            }
            Do::Upgrade => desk.upgrade()?,
        }
        assert!(desk.bytes() <= desk.logs.room);
        // The newest that ended is always there.
        assert!(now == ONE || desk.logs.runs().any(|run| run.next() == now));
    }
    desk.logs.end(now);
    desk.logs.begin(now.next());
    for viewer in &mut viewers {
        while viewer.read(&desk, &told)? {}
        assert_eq!(viewer.cursor.run, now.next(), "it did not get to the end");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// However slow a viewer is and whatever gets lost, it is told of every
    /// record of every run once and in order, or that it is missing.
    #[test]
    fn a_log_never_has_a_silent_gap(all in prop::collection::vec(anything(), 1..220)) {
        play(all).map_err(|why| TestCaseError::fail(why.to_string()))?;
    }
}

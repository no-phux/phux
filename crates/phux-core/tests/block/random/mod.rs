//! Random histories of whole hosts. After every step each of the owner's
//! promises is checked by [`judge`], which shares no code with the model.
//!
//! No fault is tolerated: there is no list of known ones. A failure prints
//! its seed, the shortest history found that breaks the same promise, and
//! what happened in it.
//!
//! ```sh
//! cargo nextest run -p phux-core every_rule_holds
//! # Longer: this many histories instead of the usual.
//! PROPTEST_CASES=500000 cargo nextest run -p phux-core every_rule_holds
//! # One history again, or a different set.
//! PROPTEST_RNG_SEED=1234 PROPTEST_CASES=1 cargo nextest run -p phux-core every_rule_holds
//! ```

mod happen;
mod heirs;
mod judge;
mod known;
mod later;
mod machine;
mod organize;
mod play;
mod request;
mod step;
mod store;
mod upheaval;
mod world;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use proptest::strategy::{Strategy, ValueTree};
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use play::play;
use step::{Act, Step};

/// Histories in a normal run.
const CASES: u64 = 3000;

/// How often each request was carried out and refused.
type Count = BTreeMap<String, (u32, u32)>;

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

fn runner(seed: u64) -> TestRunner {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&seed.to_be_bytes());
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &bytes);
    TestRunner::new_with_rng(Config::default(), rng)
}

type Tree = <proptest::strategy::BoxedStrategy<Vec<Step>> as Strategy>::Tree;

/// The history `seed` names, and the promise it breaks, if it breaks one.
fn try_seed(seed: u64, count: &mut Count) -> Option<(Tree, &'static str)> {
    let tree = step::history(seed).new_tree(&mut runner(seed)).unwrap();
    let world = play(&tree.current(), false);
    for (what, (done, refused)) in world.count {
        let sum = count.entry(what).or_default();
        sum.0 += done;
        sum.1 += refused;
    }
    let promise = world.faults.first()?.promise;
    Some((tree, promise))
}

/// A short history that breaks the same promise.
fn shrink(mut tree: Tree, promise: &'static str) -> Vec<Step> {
    let breaks = |history: &[Step]| {
        let faults = play(history, false).faults;
        faults.first().is_some_and(|fault| fault.promise == promise)
    };
    let mut best = tree.current();
    // proptest's own way: drop steps from the front, then smaller numbers.
    let mut more = tree.simplify();
    while more {
        let now = tree.current();
        more = if breaks(&now) {
            best = now;
            tree.simplify()
        } else {
            tree.complicate()
        };
    }
    // With smaller numbers more can go: one step, or one that made something
    // together with one that used it.
    loop {
        let found = shorter(&best).find(|shorter| breaks(shorter));
        let Some(found) = found else {
            return best;
        };
        best = found;
    }
}

/// Every history with one or two steps fewer. What counts requests back from
/// the latest is tried both as it is and counting one less.
fn shorter(history: &[Step]) -> impl Iterator<Item = Vec<Step>> + '_ {
    let len = history.len();
    let pairs = (0..len).flat_map(move |a| (a + 1..len).map(move |b| vec![b, a]));
    let gone = (0..len).rev().map(|at| vec![at]).chain(pairs);
    gone.flat_map(move |gone| {
        let mut plain = history.to_vec();
        for at in &gone {
            plain.remove(*at);
        }
        let mut closer = plain.clone();
        for step in &mut closer[gone[gone.len() - 1]..] {
            if let Act::Undo(pick) | Act::Retry(pick, _) = &mut step.act {
                pick.0 = pick.0.saturating_sub(1);
            }
        }
        [plain, closer]
    })
}

/// What is broken, how to see it again, and what happened.
fn tell(seed: u64, history: &[Step]) -> String {
    let world = play(history, true);
    let tale = world.tale.unwrap_or_default().join("\n    ");
    let Some(fault) = world.faults.first() else {
        return format!("seed {seed} breaks a promise only sometimes");
    };
    names(&format!(
        "seed {seed}: broken promise: {}\n  {}\n  after {} steps:\n    {tale}\n  last step: {:?}",
        fault.promise,
        fault.what,
        history.len(),
        history.last(),
    ))
}

/// The same text with each key as its number, and without what a request
/// leaves out.
fn names(text: &str) -> String {
    let mut text = text.replace(&format!("options_digest: {:?}, ", [7_u8; 32]), "");
    for absent in [
        "key", "bound_to", "runs_in", "acts_for", "external", "index", "name",
    ] {
        text = text.replace(&format!("{absent}: None, "), "");
    }
    let is_key = |c: char| c.is_ascii_lowercase() || ('2'..='7').contains(&c);
    let mut out = String::new();
    for word in text.split_inclusive(|c| !is_key(c)) {
        let (key, rest) = word.split_at(word.len().min(26));
        match key.parse::<phux_core::OperationId>() {
            Ok(key) if !rest.starts_with(is_key) => {
                let bytes = key.as_bytes();
                let n = u16::from_be_bytes([bytes[14], bytes[15]]);
                let _ = write!(out, "#{n}{rest}");
            }
            _ => out.push_str(word),
        }
    }
    out
}

/// What a normal run must have met, or the test says nothing about it:
/// requests carried out, refusals, and things that happened.
const REACHED: [&str; 43] = [
    "SessionArrange",
    "RunSaved",
    "Withdraw",
    "an old entry came in",
    "a run was taken over",
    "! HeldElsewhere ",
    "! Breaks BoundTooDeep",
    "SessionCreate",
    "SessionEnsure",
    "SessionRename",
    "SessionSetLifetime",
    "SessionSetProject",
    "SessionAccept",
    "TabOpen",
    "TabRename",
    "TabLock",
    "TabMove",
    "Open",
    "Place",
    "Swap",
    "SetDivider",
    "SetFront",
    "BlockRename",
    "SetReach",
    "SetActsFor",
    "Rebind",
    "Close",
    "UndoClose",
    "CloseExpired",
    "OwedSettled",
    "SetFacts",
    "StopRun",
    "RunAgain",
    "Undo",
    "RunStarted",
    "RunResumed",
    "RunEnded",
    "RunLost",
    "StartAgain",
    "HandOver",
    "ForgetIds",
    "an id was forgotten",
    "! CreatorAway ",
];

/// Play the histories `seeds` names. The first that breaks a promise, and how
/// often each request was carried out and refused.
fn play_all(seeds: impl Iterator<Item = u64>, stop: &AtomicBool) -> (Option<String>, Count) {
    let mut count = Count::new();
    for seed in seeds {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if let Some((tree, promise)) = try_seed(seed, &mut count) {
            stop.store(true, Ordering::Relaxed);
            return (Some(tell(seed, &shrink(tree, promise))), count);
        }
    }
    (None, count)
}

#[test]
#[expect(clippy::print_stdout, reason = "what a long run reached is its result")]
fn every_rule_holds_after_every_step() {
    let first = number("PROPTEST_RNG_SEED").unwrap_or(0);
    let cases = number("PROPTEST_CASES").unwrap_or(CASES);
    let stop = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let results: Vec<_> = std::thread::scope(|scope| {
        let start = |nth| {
            let seeds = (first + nth..first + cases).step_by(threads);
            let stop = &stop;
            scope.spawn(move || play_all(seeds, stop))
        };
        let running: Vec<_> = (0..threads as u64).map(start).collect();
        let join = |thread: std::thread::ScopedJoinHandle<'_, _>| thread.join().unwrap();
        running.into_iter().map(join).collect()
    });
    let mut count = Count::new();
    for (broken, part) in results {
        if let Some(broken) = broken {
            panic!("{broken}");
        }
        for (what, (done, refused)) in part {
            let sum = count.entry(what).or_default();
            sum.0 += done;
            sum.1 += refused;
        }
    }
    println!("{cases} histories from seed {first}, requests done and refused: {count:#?}");
    if cases >= CASES {
        let done = |name: &&str| {
            // A refusal is never carried out.
            let refusal = name.starts_with('!');
            let times = count
                .get(*name)
                .map_or(0, |n| if refusal { n.1 } else { n.0 });
            times >= 10
        };
        let never: Vec<_> = REACHED.iter().filter(|name| !done(name)).collect();
        assert!(never.is_empty(), "hardly ever met: {never:?}");
    }
}

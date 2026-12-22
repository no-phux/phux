//! The author's random histories, judged after every step, with records no
//! history leaves put in between.

use std::collections::BTreeMap;

use phux_core::block::Model;
use phux_core::{
    Actor, AuthorityId, Command, FreshKeys, InstanceId, Op, OperationId, Org, SequentialKeys,
    SessionKey, Stamp, apply,
};

use super::super::super::{Compare, Followed, Kept, Lost, Off, Step};
use super::super::world::{Dice, World};
use super::compare::{Keys, compare};
use super::damage::damage;
use super::{Kind, Report, new, old};

/// One thing that happened. What a request makes depends on nothing but the
/// request, so a history still means the same with some left out.
#[derive(Clone, Debug)]
enum Event {
    Asked(Box<Command>, u64),
    Spoiled(u64),
}

/// The first thing that was wrong, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fault {
    /// The model kept beside the records is not what they mean.
    Followed(Report),
    /// The records read again are not what they mean.
    Read(Report),
    /// They read as no model at all: the rules it would break.
    NoModel(String),
    /// The model did something else and was read again, which would hide it.
    NotFollowed(&'static str),
}

impl Fault {
    /// The same fault, however often it occurs.
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Followed(a), Self::Followed(b)) | (Self::Read(a), Self::Read(b)) => {
                a.0.keys().any(|kind| b.has(*kind))
            }
            (Self::NoModel(a), Self::NoModel(b)) => a == b,
            (Self::NotFollowed(a), Self::NotFollowed(b)) => a == b,
            _ => false,
        }
    }
}

/// The names of rules, and not of what breaks them.
fn rules(broken: &[phux_core::block::Broken]) -> String {
    let word = |rule: &phux_core::block::Rule| {
        let text = format!("{rule:?}");
        let end = text.find(|c: char| !c.is_alphanumeric());
        text[..end.unwrap_or(text.len())].to_owned()
    };
    let mut all: Vec<_> = broken.iter().map(|broken| word(&broken.rule)).collect();
    all.sort_unstable();
    all.dedup();
    all.join(" ")
}

/// The names of the rules that leave no model.
fn why_not(lost: &Lost) -> String {
    match lost {
        Lost::Broken(broken) => rules(broken),
        Lost::Differs(_) => "it differed too often".to_owned(),
    }
}

/// What a server that starts on these records has.
pub(super) fn read(org: &Org) -> Result<Kept, String> {
    let kept = Kept::start(org);
    let lost = kept.model().err().map(why_not);
    lost.map_or(Ok(kept), Err)
}

fn model(kept: &Kept) -> Result<&Model, Fault> {
    kept.model().map_err(|lost| Fault::NoModel(why_not(lost)))
}

struct Play {
    org: Org,
    /// As a release keeps it: it compares only what a request touched.
    kept: Kept,
    keys: Keys,
    /// How often a request was carried out, by name.
    done: BTreeMap<String, usize>,
}

fn word(debug: &impl std::fmt::Debug) -> String {
    let text = format!("{debug:?}");
    let end = text.find(|c: char| !c.is_alphanumeric());
    text[..end.unwrap_or(text.len())].to_owned()
}

impl Play {
    fn new() -> Result<Self, String> {
        let mut org = Org::new(
            AuthorityId::from_bytes([9; 16]),
            SessionKey::from_bytes([8; 16]),
            InstanceId::from_bytes([7; 16]),
            Stamp(1),
        );
        org.ensure_arrangements(&mut SequentialKeys::new(*b"thefirst"));
        let kept = read(&org)?;
        Ok(Self {
            org,
            kept,
            keys: Keys::default(),
            done: BTreeMap::new(),
        })
    }

    fn happens(&mut self, event: &Event) -> Result<(), Fault> {
        let changed = match event {
            Event::Asked(command, now) => self.ask(command, *now)?,
            Event::Spoiled(seed) => self.spoil(*seed)?,
        };
        if changed { self.check() } else { Ok(()) }
    }

    /// The request that takes the last one back, for every other that can be.
    fn undo_of(&self, last: &Event) -> Option<Op> {
        let Event::Asked(command, now) = last else {
            return None;
        };
        let undo = self.org.receipt(&command.operation)?.undo.as_ref()?;
        now.is_multiple_of(2).then(|| Op::OrganizationUndo {
            original: command.operation,
            expected: undo.pins.clone(),
        })
    }

    /// Whether 1.x carried it out.
    fn ask(&mut self, command: &Command, now: u64) -> Result<bool, Fault> {
        let actor = if command.op.is_report() {
            Actor::system()
        } else {
            Actor::owner()
        };
        let mut tag = [0; 8];
        tag.copy_from_slice(&command.operation.as_bytes()[8..]);
        let mut fresh = SequentialKeys::new(tag);
        let Ok(applied) = apply(&self.org, command, &actor, Stamp(now), &mut fresh) else {
            return Ok(false);
        };
        self.org.commit(&applied.transition);
        let step = Step {
            op: &command.op,
            transition: &applied.transition,
            org: &self.org,
            now: Stamp(now),
        };
        match self.kept.follow(&step, Compare::Touched) {
            // Only a damaged record has a run zero, and what follows it.
            Followed::InStep | Followed::ReadAgain(Off::NoRequest) => {}
            Followed::ReadAgain(off) | Followed::GaveUp(off) => {
                return Err(Fault::NotFollowed(match off {
                    Off::NoRequest => "no request, again and again",
                    Off::Refused { .. } => "refused",
                    Off::Differs(_) => "differs",
                }));
            }
            Followed::OutOfStep => return Err(Fault::NotFollowed("no model")),
        }
        *self.done.entry(word(&command.op)).or_default() += 1;
        Ok(true)
    }

    /// A server that starts on spoiled records reads them all.
    fn spoil(&mut self, seed: u64) -> Result<bool, Fault> {
        let Some(org) = damage(&self.org, seed) else {
            return Ok(false);
        };
        self.org = org;
        self.kept = read(&self.org).map_err(Fault::NoModel)?;
        self.keys = Keys::default();
        *self.done.entry("spoiled".to_owned()).or_default() += 1;
        Ok(true)
    }

    fn model(&self) -> Result<&Model, Fault> {
        model(&self.kept)
    }

    fn check(&mut self) -> Result<(), Fault> {
        for met in old::rarities(&self.org) {
            *self.done.entry(met.to_owned()).or_default() += 1;
        }
        let old = old::describe(&self.org);
        let (mut report, keys) = compare(&old, &new::describe(self.model()?));
        report.moved(&self.keys, &keys);
        if !report.is_empty() {
            return Err(Fault::Followed(report));
        }
        let again = read(&self.org).map_err(Fault::NoModel)?;
        let (mut report, read) = compare(&old, &new::describe(model(&again)?));
        // A restart gives everything the same key.
        report.moved(&keys, &read);
        if !report.is_empty() {
            return Err(Fault::Read(report));
        }
        self.keys = keys;
        Ok(())
    }
}

impl Report {
    /// Tabs and entries that were there and still are, under another key.
    fn moved(&mut self, was: &Keys, is: &Keys) {
        let all = [
            (&was.tabs, &is.tabs, Kind::TabKey),
            (&was.entries, &is.entries, Kind::RemoteKey),
        ];
        for (was, is, kind) in all {
            for (id, key) in was {
                self.unless(is.get(id).is_none_or(|now| now == key), kind);
            }
        }
    }
}

/// The first fault of a history, if it has one.
fn play(events: &[Event]) -> Result<Option<Fault>, String> {
    let mut play = Play::new()?;
    for event in events {
        if let Err(fault) = play.happens(event) {
            return Ok(Some(fault));
        }
    }
    Ok(None)
}

/// One of the author's histories, up to its first fault.
fn history(
    seed: u64,
    done: &mut BTreeMap<String, usize>,
) -> Result<Option<(Fault, Vec<Event>)>, String> {
    let mut play = Play::new()?;
    let mut world = World {
        dice: Dice(seed),
        org: play.org.clone(),
        kept: Kept::start(&play.org),
        release: Kept::start(&play.org),
        keys: SequentialKeys::default(),
        now: 10,
        done: Vec::new(),
        tale: Vec::new(),
    };
    let odd = world.dice.one_in(2);
    let mut events = Vec::new();
    for at in 0..60_u64 {
        // Left for later, an undo is nearly always too late.
        let undo = events.last().and_then(|last| play.undo_of(last));
        if odd && at % 15 == 14 {
            events.push(Event::Spoiled(seed.wrapping_mul(97) + at));
        } else if let Some(op) = undo.or_else(|| world.op()) {
            world.now += 1;
            let operation = OperationId::from_bytes(world.keys.fresh());
            let command = Box::new(Command { operation, op });
            events.push(Event::Asked(command, world.now));
        } else {
            continue;
        }
        let result = events.last().map_or(Ok(()), |event| play.happens(event));
        if let Err(fault) = result {
            return Ok(Some((fault, events)));
        }
        if let Some(Event::Asked(command, _)) = events.last()
            && play.org.receipt(&command.operation).is_some()
        {
            world.done.push(command.operation);
        }
        world.org = play.org.clone();
    }
    for (what, times) in play.done {
        *done.entry(what).or_default() += times;
    }
    Ok(None)
}

/// The same fault with as little as possible happening before it: runs of
/// events go, then any two, as what made something goes only with what used it.
fn shrink(fault: &Fault, mut events: Vec<Event>) -> Result<(Fault, Vec<Event>), String> {
    let mut best = fault.clone();
    let mut width = events.len() / 2;
    while width > 0 {
        let mut at = 0;
        while at < events.len() {
            let mut fewer = events.clone();
            fewer.drain(at..(at + width).min(events.len()));
            match play(&fewer)?.filter(|found| found.is_like(fault)) {
                Some(found) => (best, events) = (found, fewer),
                None => at += width,
            }
        }
        width /= 2;
    }
    let (mut a, mut b) = (0, 1);
    while a + 1 < events.len() {
        let mut fewer = events.clone();
        fewer.remove(b);
        fewer.remove(a);
        if let Some(found) = play(&fewer)?.filter(|found| found.is_like(fault)) {
            (best, events) = (found, fewer);
            (a, b) = (0, 1);
        } else if b + 1 < events.len() {
            b += 1;
        } else {
            (a, b) = (a + 1, a + 2);
        }
    }
    Ok((best, events))
}

/// Requests that must each have been judged often, damage, and what is rare
/// in the records.
const REACHED: [&str; 36] = [
    "parents that go round",
    "a session name too long",
    "a session name that can't be shown",
    "a run zero",
    "a stack",
    "a remote entry",
    "a pane listed twice",
    "a tab with nothing of its own",
    "one tab id in two sessions",
    "a job in a layout",
    "a child away from its parent",
    "a child without its parent",
    "a session its last child left",
    "a name that can't be shown",
    "an end nobody noted",
    "SessionCreate",
    "SessionEnsure",
    "SessionRename",
    "SessionSetProject",
    "SessionSetLifetime",
    "SessionDelete",
    "SessionKill",
    "InboxResolve",
    "ResourceCreate",
    "ResourceRename",
    "ResourceMove",
    "ResourceRemove",
    "ResourceTerminate",
    "ResourceRelaunch",
    "ArrangementReplace",
    "ArrangementLock",
    "ActivationStarted",
    "ActivationEnded",
    "ActivationLost",
    "OrganizationUndo",
    "spoiled",
];

/// ```sh
/// PROPTEST_CASES=20000 cargo nextest run -p phux-server the_model_is_what
/// PROPTEST_RNG_SEED=1234 PROPTEST_CASES=1 cargo nextest run -p phux-server the_model_is_what
/// ```
#[test]
fn the_model_is_what_the_records_mean_after_every_step() -> Result<(), String> {
    let set = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = set("PROPTEST_RNG_SEED").unwrap_or(0);
    let many = set("PROPTEST_CASES").unwrap_or(300);
    let mut done = BTreeMap::new();
    for seed in first..first + many {
        let Some((fault, events)) = history(seed, &mut done)? else {
            continue;
        };
        let (fault, events) = shrink(&fault, events)?;
        let tale: Vec<_> = events.iter().map(|event| format!("{event:?}")).collect();
        let tale = tale.join("\n  ");
        return Err(format!("seed {seed}: {fault:?}\n  {tale}"));
    }
    if many >= 300 {
        let rare = |what: &&&str| done.get(**what).is_none_or(|times| *times < 10);
        let rare: Vec<_> = REACHED.iter().filter(rare).collect();
        assert!(rare.is_empty(), "hardly ever judged: {rare:?} of {done:?}");
    }
    Ok(())
}

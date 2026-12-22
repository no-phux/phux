//! The author's random histories, judged after every step, with records no
//! history leaves put in between.

use std::collections::BTreeMap;

use phux_core::block::Model;
use phux_core::{
    Actor, AuthorityId, Command, FreshKeys, InstanceId, Op, OperationId, Org, SequentialKeys,
    SessionKey, Stamp, apply,
};

use super::super::super::{Step, follow, take};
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
}

impl Fault {
    /// The same fault, however often it occurs.
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Followed(a), Self::Followed(b)) | (Self::Read(a), Self::Read(b)) => {
                a.0.keys().any(|kind| b.has(*kind))
            }
            (Self::NoModel(a), Self::NoModel(b)) => a == b,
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

pub(super) fn read(org: &Org) -> Result<Model, String> {
    Model::load(take(org, None)).map_err(|broken| rules(&broken))
}

struct Play {
    org: Org,
    model: Model,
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
        let model = read(&org)?;
        Ok(Self {
            org,
            model,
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
        // Whether it kept in step or read them again is its own to say.
        follow(&mut self.model, &step).map_err(|broken| Fault::NoModel(rules(&broken)))?;
        *self.done.entry(word(&command.op)).or_default() += 1;
        Ok(true)
    }

    /// A server that starts on spoiled records reads them all.
    fn spoil(&mut self, seed: u64) -> Result<bool, Fault> {
        let Some(org) = damage(&self.org, seed) else {
            return Ok(false);
        };
        // A session needs a name. 1.x never took one nobody can read, and
        // what becomes of it is not written down: there may be no model, and
        // then for that reason only. The history goes on without.
        if old::has_unreadable_session(&org) {
            *self
                .done
                .entry("no readable session name".to_owned())
                .or_default() += 1;
            return match read(&org) {
                Err(rules) if rules != "BadName" => Err(Fault::NoModel(rules)),
                _ => Ok(false),
            };
        }
        self.org = org;
        self.model = read(&self.org).map_err(Fault::NoModel)?;
        self.keys = Keys::default();
        *self.done.entry("spoiled".to_owned()).or_default() += 1;
        Ok(true)
    }

    fn check(&mut self) -> Result<(), Fault> {
        for met in old::rarities(&self.org) {
            *self.done.entry(met.to_owned()).or_default() += 1;
        }
        let old = old::describe(&self.org);
        let (mut report, keys) = compare(&old, &new::describe(&self.model));
        report.moved(&self.keys, &keys);
        if !report.is_empty() {
            return Err(Fault::Followed(report));
        }
        let again = read(&self.org).map_err(Fault::NoModel)?;
        let (mut report, read) = compare(&old, &new::describe(&again));
        // A restart gives what comes from another machine the same key.
        let entries = |keys: &Keys| Keys {
            tabs: BTreeMap::new(),
            entries: keys.entries.clone(),
        };
        report.moved(&entries(&keys), &entries(&read));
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
        model: play.model.clone(),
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

/// The same fault with as little as possible happening before it.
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
    Ok((best, events))
}

/// Requests that must each have been judged often, damage, and what is rare
/// in the records.
const REACHED: [&str; 33] = [
    "no readable session name",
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

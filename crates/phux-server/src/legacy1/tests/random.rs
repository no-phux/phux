//! Random 1.x histories, with every request 1.x knows, and stores no history
//! of today's 1.x would leave.

use phux_core::block::Model;
use phux_core::{
    ActivationId, Actor, AuthorityId, Command, ExecState, FreshKeys, InstanceId, Op, OperationId,
    Org, ResourceKey, SequentialKeys, SessionKey, Stamp, apply,
};

use super::super::{Compare, Followed, Kept, Off, Step, agree};
use super::world::{Dice, World};

/// What a run of histories saw, to know that it saw enough.
#[derive(Default)]
pub(super) struct Seen {
    in_step: std::collections::BTreeMap<String, usize>,
    odd: usize,
    no_request: usize,
}

fn text<T: std::fmt::Debug>(debug: &T) -> String {
    format!("{debug:?}")
}

fn model(kept: &Kept) -> Result<&Model, String> {
    kept.model().map_err(text)
}

fn word(op: &Op) -> String {
    let text = text(op);
    let end = text.find([' ', '{', '(']).unwrap_or(text.len());
    text[..end].to_owned()
}

impl World {
    pub(super) fn new(seed: u64) -> Self {
        let org = Org::new(
            AuthorityId::from_bytes([9; 16]),
            SessionKey::from_bytes([8; 16]),
            InstanceId::from_bytes([7; 16]),
            Stamp(1),
        );
        Self::over(org, seed)
    }

    /// Histories that go on from records there are.
    fn over(mut org: Org, seed: u64) -> Self {
        // Far from the keys of any frozen record.
        let mut keys = SequentialKeys::new(*b"stepping");
        org.ensure_arrangements(&mut keys);
        let latest = org.receipts().map(|row| row.at.as_millis()).max();
        Self {
            kept: Kept::start(&org),
            release: Kept::start(&org),
            dice: Dice(seed),
            org,
            keys,
            now: latest.unwrap_or(0) + 10,
            done: Vec::new(),
            tale: Vec::new(),
        }
    }

    fn step(&mut self, seen: &mut Seen) -> Result<(), String> {
        let Some(op) = self.op() else {
            return Ok(());
        };
        self.now += 1;
        let command = Command {
            operation: OperationId::from_bytes(self.keys.fresh()),
            op,
        };
        let actor = if command.op.is_report() {
            Actor::system()
        } else {
            Actor::owner()
        };
        let now = Stamp(self.now);
        let Ok(applied) = apply(&self.org, &command, &actor, now, &mut self.keys) else {
            return Ok(());
        };
        self.tale.push(text(&command.op));
        self.done.push(command.operation);
        self.org.commit(&applied.transition);
        let step = Step {
            op: &command.op,
            transition: &applied.transition,
            org: &self.org,
            now,
        };
        let before = model(&self.kept)?.clone();
        let followed = self.kept.follow(&step, Compare::All);
        if self.release.follow(&step, Compare::Touched) != followed {
            return Err("a release would do something else".to_owned());
        }
        match followed {
            Followed::InStep => {
                *seen.in_step.entry(word(&command.op)).or_default() += 1;
                // Had the model done nothing, looking only at what changed
                // would have shown it.
                let few = agree::touched(&before, &before, &step).is_empty();
                if few != agree::all(&before, &self.org).is_empty() {
                    return Err("looking at what changed missed something".to_owned());
                }
            }
            Followed::ReadAgain(Off::NoRequest) => {
                seen.no_request += 1;
                // A start, so that a long history never runs out of them.
                (self.kept, self.release) = (Kept::start(&self.org), Kept::start(&self.org));
            }
            off => return Err(text(&off)),
        }
        let differs = agree::all(model(&self.kept)?, &self.org);
        if model(&self.release)? != model(&self.kept)? {
            return Err("a release has something else".to_owned());
        }
        if !differs.is_empty() {
            return Err(format!("differs: {differs:?}"));
        }
        self.reads()
    }

    /// Whatever 1.x has is a model, without knowing the one before.
    fn reads(&self) -> Result<(), String> {
        let read = Kept::start(&self.org);
        let blocks = model(&read)?.blocks().count();
        if blocks < self.org.resources().count() {
            return Err("a resource is missing".to_owned());
        }
        Ok(())
    }

    /// What damage, or an older 1.x, may have left.
    fn make_odd(&mut self, seen: &mut Seen) -> Result<(), String> {
        let mut resources: Vec<_> = self.org.resources().cloned().collect();
        for row in &mut resources {
            let Some(run) = &mut row.activation else {
                continue;
            };
            let states = [
                ExecState::Starting,
                ExecState::Running,
                ExecState::Stopping,
                ExecState::Completed,
                ExecState::Failed,
                ExecState::Lost,
                ExecState::Abandoned,
            ];
            if self.dice.one_in(2) {
                run.state = self.dice.of(&states).unwrap_or(run.state);
                seen.odd += 1;
                // Written only together with the start, whatever the version.
                if run.state == ExecState::Starting {
                    run.host_proc = None;
                }
            }
            if self.dice.one_in(8) {
                run.id = ActivationId::ZERO;
            }
            if self.dice.one_in(4) {
                row.name = Some("\u{1b}[31m".to_owned());
            }
            if self.dice.one_in(6) {
                row.provenance.parent = Some(ResourceKey::from_bytes([0xee; 16]));
            }
        }
        let mut sessions: Vec<_> = self.org.sessions().cloned().collect();
        for (row, n) in sessions.iter_mut().zip(1..) {
            let odd = [
                " ".repeat(n),
                format!("{}\t", row.name),
                "\u{7}".repeat(n),
                format!("{}{n}", "é".repeat(150)),
            ];
            if self.dice.one_in(3) {
                row.name = self.dice.of(&odd).unwrap_or_default();
            }
            row.awaiting_organization = self.dice.one_in(2);
        }
        self.org = Org::restore(
            *self.org.authority(),
            self.org.instance(),
            sessions,
            resources,
            self.org.arrangements().cloned(),
            self.org.receipts().cloned(),
        )
        .map_err(|broken| text(&broken))?;
        (self.kept, self.release) = (Kept::start(&self.org), Kept::start(&self.org));
        self.tale.push("made odd".to_owned());
        self.reads()
    }
}

fn history(seed: u64, saw: &mut Seen) -> Result<(), String> {
    let mut world = World::new(seed);
    let odd = world.dice.one_in(2);
    world.go(30, saw)?;
    if odd {
        world.make_odd(saw)?;
    }
    world.go(30, saw)
}

impl World {
    pub(super) fn go(&mut self, steps: usize, saw: &mut Seen) -> Result<(), String> {
        for _ in 0..steps {
            self.step(saw).map_err(|why| {
                let from = self.tale.len().saturating_sub(12);
                format!("{why}\n  {}", self.tale[from..].join("\n  "))
            })?;
        }
        Ok(())
    }
}

/// Go on from `org` in several ways, each step followed and compared.
pub(super) fn goes_on_from(org: &Org) -> Result<(), String> {
    let mut saw = Seen::default();
    for seed in 0..6 {
        let mut world = World::over(org.clone(), seed);
        let gone_on = world.go(60, &mut saw);
        gone_on.map_err(|why| format!("seed {seed}: {why}"))?;
    }
    let followed: usize = saw.in_step.values().sum();
    if followed < 50 {
        return Err(format!("only {followed} requests were followed"));
    }
    Ok(())
}

/// Every request that is translated leaves the model as the records are, and
/// whatever records 1.x has make a model.
#[test]
fn every_store_1x_accepts_becomes_a_model_and_stays_in_step() -> Result<(), String> {
    let set = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = set("PROPTEST_RNG_SEED").unwrap_or(0);
    let many = set("PROPTEST_CASES").unwrap_or(200);
    let mut seen = Seen::default();
    for seed in first..first + many {
        history(seed, &mut seen).map_err(|why| format!("seed {seed}: {why}"))?;
    }
    if many < 200 {
        return Ok(());
    }
    assert!(seen.odd > 50);
    // Rare even here, where many runs are run zero.
    let followed: usize = seen.in_step.values().sum();
    assert!(seen.no_request * 100 < followed, "{}", seen.no_request);
    for op in [
        "SessionCreate",
        "SessionEnsure",
        "SessionRename",
        "SessionSetProject",
        "SessionSetLifetime",
        "SessionDelete",
        "SessionKill",
        "ResourceMove",
        "ResourceMoveMany",
        "ResourceRemove",
        "OrganizationUndo",
        "ArrangementLock",
        "InboxResolve",
        "ResourceCreate",
        "ArrangementReplace",
        "ResourceRename",
        "ResourceTerminate",
        "ResourceRelaunch",
        "ActivationStarted",
        "ActivationEnded",
        "ActivationLost",
        "ResourceLaunchReported",
    ] {
        let times = seen.in_step.get(op).copied().unwrap_or(0);
        assert!(times > 10, "{op} was followed only {times} times");
    }
    Ok(())
}

//! Random 1.x histories, with every request 1.x knows, and stores no history
//! of today's 1.x would leave.

use phux_core::block::Model;
use phux_core::{
    Actor, AuthorityId, Command, ExecState, FreshKeys, InstanceId, Op, OperationId, Org,
    ResourceKey, SequentialKeys, SessionKey, Stamp, apply,
};

use super::super::{Followed, Off, Step, agree, follow, take};
use super::world::{Dice, World};

/// What a run of histories saw, to know that it saw enough.
#[derive(Default)]
struct Seen {
    in_step: std::collections::BTreeMap<String, usize>,
    odd: usize,
    no_request: usize,
}

fn text(debug: &impl std::fmt::Debug) -> String {
    format!("{debug:?}")
}

fn word(op: &Op) -> String {
    let text = text(op);
    let end = text.find([' ', '{', '(']).unwrap_or(text.len());
    text[..end].to_owned()
}

impl World {
    fn new(seed: u64) -> Result<Self, String> {
        let org = Org::new(
            AuthorityId::from_bytes([9; 16]),
            SessionKey::from_bytes([8; 16]),
            InstanceId::from_bytes([7; 16]),
            Stamp(1),
        );
        let mut keys = SequentialKeys::default();
        let mut org = org;
        org.ensure_arrangements(&mut keys);
        let model = Model::load(take(&org, None)).map_err(|broken| text(&broken))?;
        Ok(Self {
            dice: Dice(seed),
            org,
            model,
            keys,
            now: 10,
            done: Vec::new(),
            tale: Vec::new(),
        })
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
        let before = self.model.clone();
        let followed = follow(&mut self.model, &step).map_err(|broken| text(&broken))?;
        match followed {
            Followed::InStep => {
                *seen.in_step.entry(word(&command.op)).or_default() += 1;
                // Had the model done nothing, looking only at what changed
                // would have shown it.
                let few = agree::touched(&before, &step).is_empty();
                if few != agree::all(&before, &self.org).is_empty() {
                    return Err("looking at what changed missed something".to_owned());
                }
            }
            Followed::ReadAgain(Off::NotTranslated) => {}
            Followed::ReadAgain(Off::NoRequest) => seen.no_request += 1,
            Followed::ReadAgain(off) => return Err(text(&off)),
        }
        let differs = agree::all(&self.model, &self.org);
        if !differs.is_empty() {
            return Err(format!("differs: {differs:?}"));
        }
        self.reads()
    }

    /// Whatever 1.x has is a model, without knowing the one before.
    fn reads(&self) -> Result<(), String> {
        let model = Model::load(take(&self.org, None)).map_err(|broken| text(&broken))?;
        let blocks = model.blocks().count();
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
            if self.dice.one_in(4) {
                row.name = Some("\u{1b}[31m".to_owned());
            }
            if self.dice.one_in(6) {
                row.provenance.parent = Some(ResourceKey::from_bytes([0xee; 16]));
            }
        }
        let mut sessions: Vec<_> = self.org.sessions().cloned().collect();
        for row in &mut sessions {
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
        self.model = Model::load(take(&self.org, None)).map_err(|broken| text(&broken))?;
        self.tale.push("made odd".to_owned());
        self.reads()
    }
}

fn history(seed: u64, saw: &mut Seen) -> Result<(), String> {
    let mut world = World::new(seed)?;
    let odd = world.dice.one_in(2);
    for at in 0..60 {
        let mut done = world.step(saw);
        if done.is_ok() && odd && at == 30 {
            done = world.make_odd(saw);
        }
        done.map_err(|why| {
            let from = world.tale.len().saturating_sub(12);
            let tale = world.tale[from..].join("\n  ");
            format!("seed {seed}: {why}\n  {tale}")
        })?;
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
        history(seed, &mut seen)?;
    }
    if many < 200 {
        return Ok(());
    }
    assert!(seen.odd > 50);
    // Rare even here, where every second session is an import.
    let followed: usize = seen.in_step.values().sum();
    assert!(seen.no_request * 1000 < followed, "{}", seen.no_request);
    for op in [
        "SessionCreate",
        "SessionEnsure",
        "SessionRename",
        "SessionSetProject",
        "SessionSetLifetime",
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

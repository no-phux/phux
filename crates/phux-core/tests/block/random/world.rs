//! Three hosts, what is on its way between them, and one clock.

use std::collections::BTreeMap;
use std::rc::Rc;

use phux_core::block::{
    Applied, BlockKey, Command, Effect, Given, Home, HostKey, NewBlock, Refusal, TabKey, apply,
};
use phux_core::{FreshKeys, InstanceId, OperationId, SessionKey, Stamp};

use super::judge::view::View;
use super::judge::{self, Case, Fault, Undone};
use super::machine::{Ask, Done, Machine};

/// Fresh keys for every host and every kind, numbered in one row.
pub struct Keys(u16);

impl FreshKeys for Keys {
    fn fresh(&mut self) -> [u8; 16] {
        self.0 += 1;
        numbered(self.0)
    }
}

pub fn numbered(n: u16) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[14..].copy_from_slice(&n.to_be_bytes());
    bytes
}

/// What a host link carries.
pub enum Mail {
    /// Start a block another host opened here.
    Open(HostKey, Box<NewBlock>),
    /// Another host closed one of ours.
    Close(HostKey, BlockKey, OperationId, bool),
    /// The host a close was owed to has heard of it.
    Closed(HostKey, BlockKey, OperationId),
}

pub struct World {
    pub machines: Vec<Machine>,
    pub now: u64,
    pub mail: Vec<(usize, Mail)>,
    keys: Keys,
    operations: u16,
    pub faults: Vec<Fault>,
    /// What happened, in words, if someone is going to read it.
    pub tale: Option<Vec<String>>,
    /// How often each request was carried out and refused.
    pub count: BTreeMap<String, (u32, u32)>,
}

impl World {
    pub fn new(tell: bool) -> Self {
        let machines = (1..=3).map(|n| {
            Machine::new(
                HostKey::from_bytes(numbered(n)),
                SessionKey::from_bytes(numbered(3 + n)),
                InstanceId::from_bytes(numbered(6 + n)),
            )
        });
        Self {
            machines: machines.collect(),
            now: 1000,
            mail: Vec::new(),
            keys: Keys(9),
            operations: 0,
            faults: Vec::new(),
            tale: tell.then(Vec::new),
            count: BTreeMap::new(),
        }
    }

    pub fn fresh(&mut self) -> [u8; 16] {
        self.keys.fresh()
    }

    pub fn fresh_block(&mut self) -> BlockKey {
        BlockKey::from_bytes(self.fresh())
    }

    pub fn fresh_tab(&mut self) -> TabKey {
        TabKey::from_bytes(self.fresh())
    }

    pub fn host_number(&self, host: HostKey) -> usize {
        let at = self.machines.iter().position(|m| m.host() == host);
        at.expect("only these hosts exist")
    }

    pub fn say(&mut self, what: impl FnOnce() -> String) {
        if let Some(tale) = &mut self.tale {
            tale.push(what());
        }
    }

    pub fn fault(&mut self, promise: &'static str, what: String) {
        self.faults.push(Fault { promise, what });
    }

    /// Send a new request to a host.
    pub fn send(&mut self, at: usize, ask: Ask) -> Option<Applied> {
        self.operations += 1;
        let mut operation = numbered(self.operations);
        operation[0] = b'o';
        self.deliver(at, OperationId::from_bytes(operation), ask)
    }

    fn apply(&mut self, at: usize, command: &Command, ask: &Ask) -> Result<Applied, Refusal> {
        let machine = &self.machines[at];
        let given = Given {
            server: machine.server,
            creators: &machine.creators,
            filled: &ask.filled,
            line1: matches!(command.op, phux_core::block::Op::SessionArrange { .. }),
            may: &|verb, record| {
                let barred = ask.barred.as_ref();
                barred.is_none_or(|(no, on)| (*no, on) != (verb, record))
            },
        };
        let now = Stamp(self.now);
        let caller = &ask.caller;
        apply(&machine.model, command, &given, caller, now, &mut self.keys)
    }

    /// Carry a request to a host, commit what comes back, and judge it.
    pub fn deliver(&mut self, at: usize, operation: OperationId, ask: Ask) -> Option<Applied> {
        self.now += 1;
        let command = Command {
            operation,
            op: ask.op.clone(),
        };
        let before = self.machines[at].done.last();
        let before = before.map(|done| Rc::clone(&done.after));
        // Something other than a request may have changed the store.
        let now = self.machines[at].view();
        let before = before
            .filter(|last| **last == now)
            .unwrap_or_else(|| Rc::new(now));
        let result = self.apply(at, &command, &ask);
        self.record(at, &command, &ask, &result);
        let machine = &mut self.machines[at];
        let case = |after, applied, undone| Case {
            before: &before,
            after,
            op: &command.op,
            operation,
            ask: &ask,
            now: Stamp(self.now),
            server: machine.server,
            creators: &machine.creators,
            applied,
            undone,
        };
        let undone = Undone::find(&machine.done, &command.op);
        let applied = match result {
            Err(refusal) => {
                let case = case(&before, None, undone);
                judge::refused(&case, &refusal, &mut self.faults);
                return None;
            }
            Ok(applied) => applied,
        };
        let mut model = machine.model.clone();
        model.commit(&applied.transition);
        let after = Rc::new(super::judge::view::View::of(&model, &super::machine::ids()));
        let case = case(&after, Some(&applied), undone);
        judge::accepted(&case, &mut self.faults);
        judge::heirs::check(&case, &machine.model, &model, &mut self.faults);
        judge::history::receipts(&case, &machine.model, &model, &mut self.faults);
        let given = |key| machine.memory.borrow().was_given(key);
        judge::ids::forgotten(&case, &machine.model, given, &mut self.faults);
        let mut memory = machine.memory.borrow_mut();
        memory.check(&case, &mut self.faults);
        drop(memory);
        judge::history::remember(machine, &before, &after, &mut self.faults);
        let machine = &mut self.machines[at];
        machine.model = model;
        machine.store.write(&applied.transition);
        machine.bury(&before, &after);
        self.count_events(&before, &after);
        self.check_beside(at, &command.op);
        self.post(at, &ask, &applied);
        self.ask_again(at, &command, &ask, &applied);
        self.machines[at].done.push(Done {
            command,
            ask,
            applied: applied.clone(),
            before,
            after,
        });
        Some(applied)
    }

    /// Count what no request says by its name, so a run can tell it happened.
    fn count_events(&mut self, before: &View, after: &View) {
        let mut happened = Vec::new();
        for is in after.blocks.values() {
            let was = before.blocks.get(&is.key);
            let run = |block: &phux_core::block::Block| {
                let run = block.run.as_ref();
                run.map(|run| (run.id, run.generation))
            };
            let (old, new) = (was.and_then(run), run(is));
            if let (Some(old), Some(new)) = (old, new)
                && old.0 == new.0
                && old.1 != new.1
            {
                happened.push("a run was taken over");
            }
            let entry = matches!(is.home, Home::Unmatched { .. });
            if entry && was.is_none() {
                happened.push("an old entry came in");
            }
        }
        if after.externals.len() < before.externals.len() {
            happened.push("an id was forgotten");
        }
        for what in happened {
            self.count.entry(what.to_owned()).or_default().0 += 1;
        }
    }

    fn record(
        &mut self,
        at: usize,
        command: &Command,
        ask: &Ask,
        result: &Result<Applied, Refusal>,
    ) {
        let word = |text: String| -> String {
            let end = text.find(|c: char| !c.is_alphanumeric());
            text[..end.unwrap_or(text.len())].to_owned()
        };
        let request = word(format!("{:?}", command.op));
        let count = self.count.entry(request).or_default();
        match result {
            Ok(_) => count.0 += 1,
            Err(refusal) => {
                count.1 += 1;
                let rule = match refusal {
                    Refusal::Breaks(broken) => word(format!("{:?}", broken.rule)),
                    _ => String::new(),
                };
                let refusal = format!("! {} {rule}", word(format!("{refusal:?}")));
                self.count.entry(refusal).or_default().1 += 1;
            }
        }
        self.say(|| {
            let who = (&ask.caller.actor.principal, ask.caller.block);
            let creator = ask.caller.creator.as_ref();
            let creator = creator.map(|by| format!(" as {} gen {}", by.name, by.generation));
            let barred = ask.barred.as_ref();
            let barred = barred.map(|(verb, on)| format!(" barred from {verb:?} on {on}"));
            let answer = match result {
                Ok(applied) => format!("ok {:?} {:?}", applied.reply, applied.effects),
                Err(refusal) => format!("REFUSED {refusal:?}"),
            };
            format!(
                "host {at}: {who:?}{}{} asks {:?} {:?}\n      -> {answer}",
                creator.unwrap_or_default(),
                barred.unwrap_or_default(),
                command.operation,
                command.op,
            )
        });
    }

    /// Put what other hosts must hear on its way.
    fn post(&mut self, at: usize, ask: &Ask, applied: &Applied) {
        let from = self.machines[at].host();
        for effect in &applied.effects {
            match effect {
                Effect::Start { block, .. } if block.host != from => {
                    let phux_core::block::Op::Open { block: new, .. } = &ask.op else {
                        continue;
                    };
                    let new = NewBlock {
                        key: Some(block.block),
                        bound_to: None,
                        ..(**new).clone()
                    };
                    let to = self.host_number(block.host);
                    self.mail.push((to, Mail::Open(from, Box::new(new))));
                }
                Effect::Tell {
                    host,
                    block,
                    close,
                    force,
                } => {
                    let to = self.host_number(*host);
                    self.mail
                        .push((to, Mail::Close(from, *block, *close, *force)));
                }
                _ => {}
            }
        }
    }

    /// The same request at once again, as after a lost answer.
    fn ask_again(&mut self, at: usize, command: &Command, ask: &Ask, first: &Applied) {
        if first.transition.receipt.is_none() {
            return;
        }
        let again = self.apply(at, command, ask);
        judge::history::retried(&again, first, false, &mut self.faults);
    }

    /// Send an earlier request again, or a different one under its id.
    pub fn retry(&mut self, at: usize, nth: usize, again: super::step::Again) {
        use super::step::Again;
        let id = self.machines[at].done[nth].command.operation;
        // The last time it was carried out: a forgotten one may be new again.
        let done = self.machines[at].done.iter().rev();
        let done = done.into_iter().find(|done| done.command.operation == id);
        let done = done.expect("it was carried out");
        let (mut ask, mut command) = (done.ask.clone(), done.command.clone());
        let (first, after) = (done.applied.clone(), Rc::clone(&done.after));
        let kept = self.machines[at].model.receipt(command.operation).is_some();
        if !kept {
            let report = first.transition.receipt.is_none() && self.once(at, &command, &first);
            if first.transition.receipt.is_none() && !report {
                return;
            }
            self.say(|| format!("host {at}: {:?} comes again", command.operation));
            let before = self.machines[at].view();
            if self.deliver(at, command.operation, ask).is_some() && report {
                let now = self.machines[at].view();
                judge::history::reported_twice(&before, &now, &mut self.faults);
            }
            return;
        }
        let kept = self.machines[at].model.receipt(command.operation);
        let renamed = kept.is_some_and(|kept| kept.op != command.op);
        // A creator that lost its connection asks again through a new one.
        if let Some(by) = &mut ask.caller.creator {
            let live = self.machines[at].creators.get(&by.name);
            let Some(newest) = live.and_then(|live| live.last()) else {
                return;
            };
            by.generation = *newest;
        }
        // 1.x tells anyone the first answer.
        let line1 = matches!(command.op, phux_core::block::Op::SessionArrange { .. });
        if line1 && matches!(again, Again::OtherCaller) {
            return;
        }
        match again {
            Again::Same => {}
            Again::OtherOp => {
                command.op = phux_core::block::Op::UndoClose { close: None };
                if command.op == ask.op {
                    return;
                }
                ask.filled.clear();
            }
            Again::OtherCaller => {
                ask.caller.actor.principal =
                    phux_core::PrincipalId::Credential("someone else".to_owned());
            }
        }
        let answer = self.apply(at, &command, &ask);
        self.say(|| format!("host {at}: {command:?} again ({again:?})\n      -> {answer:?}"));
        match again {
            Again::Same => judge::history::retried(&answer, &first, renamed, &mut self.faults),
            _ if answer == Err(Refusal::Reused) => {}
            _ => self.fault(
                "an id means one request by one caller",
                format!("{again:?} of {command:?} got {answer:?}, first left {after:?}"),
            ),
        }
    }

    /// Whether a report heard a second time must count once.
    ///
    /// Most need no such promise: the server hands each to the model once, in
    /// the order it was sent, so the same words again are news. Not these. An
    /// answer comes over a host link and may come twice, a timer may fire
    /// twice, and a start or an end names one run that starts and ends once.
    fn once(&self, at: usize, command: &Command, first: &Applied) -> bool {
        use phux_core::block::Op;
        match &command.op {
            Op::CloseExpired { .. } | Op::OwedSettled { .. } => true,
            // One whose block is gone is told to stop once more: that does no
            // harm, and never stopping does.
            Op::RunStarted { block, run, .. } => {
                let mut stops = self.machines[at].model.stops();
                let here = self.machines[at].model.block(*block);
                let here = here.and_then(|block| block.run.as_ref());
                // Nor one another server heard: that is news to this one.
                here.is_none_or(|run| run.server == self.machines[at].server)
                    && !stops.any(|stop| (stop.block, stop.run.id) == (*block, *run))
            }
            // Unless the block is another life under the same key, whose runs
            // may count from one again.
            Op::RunEnded { block, .. } => {
                let done = self.machines[at].done.iter();
                let mut done = done.filter(|done| done.applied.operation == first.operation);
                let alias = |view: &super::judge::view::View| {
                    view.blocks.get(block).map(|block| block.alias)
                };
                let was = done.next_back().map(|done| alias(&done.before));
                was == Some(alias(&self.machines[at].view()))
            }
            _ => false,
        }
    }

    /// What the store keeps beside the rows belongs to blocks that are here.
    fn check_beside(&mut self, at: usize, op: &phux_core::block::Op) {
        use super::store::Table::{Gone, Options, Saved};
        use phux_core::block::{Op, Outcome};
        let machine = &self.machines[at];
        let store = &machine.store;
        let wrong = machine.model.blocks().find(|block| {
            // One put back under its key did not go.
            // An entry nobody can match has nothing that could start.
            let starts = !matches!(block.home, Home::Unmatched { .. });
            (starts && !store.has(Options, block.key)) || store.has(Gone, block.key)
        });
        let mut faults = Vec::new();
        if let Some(block) = wrong {
            faults.push(format!("{:?} has no options or is marked gone", block.key));
        }
        let saved = match op {
            Op::RunSaved { block, digest, .. } => Some((*block, digest.is_some())),
            Op::RunEnded {
                block,
                outcome: Outcome::Exited { .. },
                ..
            } => Some((*block, false)),
            _ => None,
        };
        if let Some((block, want)) =
            saved.filter(|(block, _)| machine.model.block(*block).is_some())
        {
            let has = store.has(Saved, block);
            if has != want {
                faults.push(format!("saved state of {block:?} by {op:?}"));
            }
        }
        for what in faults {
            self.fault("what a block needs to run again is kept with it", what);
        }
    }

    /// Blocks that run on a host itself.
    pub fn at_home(&self, at: usize) -> Vec<BlockKey> {
        let blocks = self.machines[at].model.blocks();
        let here = blocks.filter(|block| block.home == Home::Here);
        here.map(|block| block.key).collect()
    }

    /// Whether the store holds what memory does.
    pub fn check_store(&mut self, at: usize) {
        let stored = self.machines[at].store.load();
        let same = stored.as_ref() == Ok(&self.machines[at].model);
        if !same {
            let memory = format!("{:?}", self.machines[at].model);
            let stored = stored.map_or_else(|broken| broken, |stored| format!("{stored:?}"));
            self.fault(
                "a restart loses nothing",
                format!("memory {memory}\nstore {stored}"),
            );
        }
    }
}

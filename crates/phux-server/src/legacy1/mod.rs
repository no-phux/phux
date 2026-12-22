//! The 2.0 block model kept in step with this server's 1.x records.
//!
//! 1.x stays in charge: it has answered and stored a request before anything
//! here sees it. [`Kept::follow`] then does the same to the model, by asking
//! it for the same thing in its own words ([`translate`]), and checks that
//! both ended up the same ([`agree`]). A difference is never visible to a
//! client: the model is read again from what 1.x has ([`take`]), and the
//! caller logs it.
//!
//! Following costs what the request touches. Reading everything costs as much
//! as there is, so it is rare: when the model differs, and then only so often.
//! After that, or when the 1.x records make no model, there is none until the
//! next start or upgrade, and [`Kept::model`] says so.

mod agree;
mod describe;
mod given;
mod take;
#[cfg(test)]
mod tests;
mod translate;

use std::collections::HashMap;
use std::mem::{Discriminant, discriminant};

use phux_core::block::{self, Broken, Model, Record};
use phux_core::{Delta, Op, Org, Stamp, Transition};

#[cfg(debug_assertions)]
pub(crate) use describe::word;
#[cfg(feature = "line2")]
pub(crate) use take::tab_key;
pub(crate) use take::{block_key, take};

/// How often one kind of request may differ before the model is given up.
/// Reading again would only hide that it always does.
const SAME_KIND: u32 = 3;

/// How often the model may be read again between two starts, whatever differs.
const READS: u32 = 16;

/// A 1.x request that has been stored.
pub(crate) struct Step<'a> {
    /// The request.
    pub(crate) op: &'a Op,
    /// What 1.x committed for it.
    pub(crate) transition: &'a Transition,
    /// The 1.x records after it.
    pub(crate) org: &'a Org,
    /// When.
    pub(crate) now: Stamp,
}

/// Which records are compared after each request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compare {
    /// Those it changed. What a release is to do.
    #[cfg_attr(not(test), expect(dead_code, reason = "no release follows yet"))]
    Touched,
    /// Those, then every one there is. For debug builds and tests.
    All,
}

/// What came of following a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Followed {
    /// The model did the same.
    InStep,
    /// It did not, so it was read again from the 1.x records.
    ReadAgain(Off),
    /// It did not, and there is no model from now on. Said once.
    GaveUp(Off),
    /// There was no model to follow with.
    OutOfStep,
}

/// Why the model did not do the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Off {
    /// The model has no request for it: the first run after run zero, which
    /// only a damaged record can have.
    NoRequest,
    /// The model refused what 1.x did.
    Refused {
        /// What it was asked.
        op: Box<block::Op>,
        /// Its answer.
        why: Box<block::Refusal>,
    },
    /// It did something else to these records.
    Differs(Vec<Differs>),
}

/// A record that is not the same in the model and in 1.x.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Differs {
    record: Record,
    /// Where in it, never what.
    fields: Vec<String>,
}

/// Why there is no model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lost {
    /// The 1.x records make none, because of these.
    Broken(Vec<Broken>),
    /// It differed too often, last about these records.
    Differs(Vec<Record>),
}

/// The model, or why there is none.
pub(crate) struct Kept {
    state: Result<Model, Lost>,
    /// How often each kind of request differed.
    differed: HashMap<Discriminant<Op>, u32>,
    reads: u32,
}

impl Kept {
    /// Read the 1.x records, at a start or after an upgrade: the only times a
    /// model that was given up comes back.
    pub(crate) fn start(org: &Org) -> Self {
        Self {
            state: read(org),
            differed: HashMap::new(),
            reads: 0,
        }
    }

    /// The model, only while it is in step with 1.x.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub(crate) const fn model(&self) -> Result<&Model, &Lost> {
        self.state.as_ref()
    }

    /// Bring the model to where 1.x is after `step`.
    ///
    /// Call it once the store has committed the request: a refusal by 1.x,
    /// by the limits checked before the store or by the store itself is not
    /// a change.
    pub(crate) fn follow(&mut self, step: &Step<'_>, compare: Compare) -> Followed {
        let Ok(model) = &self.state else {
            return Followed::OutOfStep;
        };
        if step.transition.deltas.is_empty() {
            return Followed::InStep;
        }
        let off = match same(model, step, compare) {
            Ok(next) => {
                self.state = Ok(next);
                return Followed::InStep;
            }
            Err(off) => off,
        };
        self.state = if self.may_read(step.op) {
            read(step.org)
        } else {
            Err(Lost::Differs(about(&off, step)))
        };
        if self.state.is_ok() {
            Followed::ReadAgain(off)
        } else {
            Followed::GaveUp(off)
        }
    }

    /// Whether to read everything once more, and count it.
    fn may_read(&mut self, op: &Op) -> bool {
        let times = self.differed.entry(discriminant(op)).or_default();
        *times += 1;
        self.reads += 1;
        *times < SAME_KIND && self.reads <= READS
    }
}

fn read(org: &Org) -> Result<Model, Lost> {
    Model::load(take(org)).map_err(Lost::Broken)
}

/// The model after `step`, if it does the same.
fn same(model: &Model, step: &Step<'_>, compare: Compare) -> Result<Model, Off> {
    let next = translate::translate(model, step)?;
    let mut differs = agree::touched(model, &next, step);
    if compare == Compare::All && differs.is_empty() {
        differs = agree::all(&next, step.org);
    }
    if differs.is_empty() {
        Ok(next)
    } else {
        Err(Off::Differs(differs))
    }
}

/// The records a difference is about: those that differ, or all the request
/// changed if the model did not do it at all.
fn about(off: &Off, step: &Step<'_>) -> Vec<Record> {
    if let Off::Differs(records) = off {
        return records.iter().map(|row| row.record.clone()).collect();
    }
    let changed = step.transition.deltas.iter().filter_map(|delta| {
        Some(match delta {
            Delta::PutSession(row) => Record::Session(row.key),
            Delta::DeleteSession(key) => Record::Session(*key),
            Delta::PutResource(row) => Record::Block(block_key(row.key)),
            Delta::RemoveResource(key) => Record::Block(block_key(*key)),
            Delta::PutArrangement(row) => match row.owner {
                phux_core::ArrangementOwner::Session(key) => Record::Session(key),
                phux_core::ArrangementOwner::Workspace(_) => return None,
            },
            Delta::DeleteArrangement(_) => return None,
        })
    });
    changed.collect()
}

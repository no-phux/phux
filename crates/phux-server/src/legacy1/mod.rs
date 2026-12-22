//! The 2.0 block model kept in step with this server's 1.x records.
//!
//! 1.x stays in charge: it has answered and stored a request before anything
//! here sees it. [`follow`] then does the same to the model, by asking it for
//! the same thing in its own words ([`translate`]), and checks that both
//! ended up the same ([`agree`]). A difference is never visible to a client:
//! the model takes what 1.x has ([`take`]) and the caller logs it.
//!
//! Following costs what the request touches. Looking at every record is for
//! tests, debug builds, startup and upgrades.

mod agree;
mod given;
mod take;
#[cfg(test)]
mod tests;
mod translate;

use phux_core::block::{self, Broken, Model, Record};
use phux_core::{Op, Org, Stamp, Transition};

pub(crate) use take::take;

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

/// How the model got to where 1.x is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Followed {
    /// It did the same.
    InStep,
    /// It did not, so it was read again from the 1.x records.
    ReadAgain(Off),
}

/// Why the model did not do the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Off {
    /// This kind of request is not translated yet.
    NotTranslated,
    /// The model has no request for it: an imported session nobody accepted
    /// yet, which had nothing the model could hold, has something now.
    NoRequest,
    /// The model refused what 1.x did.
    Refused {
        /// What it was asked.
        op: Box<block::Op>,
        /// Its answer.
        why: Box<block::Refusal>,
    },
    /// It did something else to these records.
    Differs(Vec<Record>),
}

/// Bring `model` to where 1.x is after `step`.
///
/// Call it once the store has committed the request: a refusal by 1.x, by
/// the limits checked before the store or by the store itself is not a
/// change.
///
/// # Errors
///
/// The 1.x records that no model can hold. `model` is then as it was, and
/// out of step.
pub(crate) fn follow(model: &mut Model, step: &Step<'_>) -> Result<Followed, Vec<Broken>> {
    if step.transition.deltas.is_empty() {
        return Ok(Followed::InStep);
    }
    let off = match translate::translate(model, step) {
        Ok(next) => {
            let mut differs = agree::touched(&next, step);
            if cfg!(debug_assertions) && differs.is_empty() {
                differs = agree::all(&next, step.org);
            }
            if differs.is_empty() {
                *model = next;
                return Ok(Followed::InStep);
            }
            Off::Differs(differs)
        }
        Err(off) => off,
    };
    *model = Model::load(take(step.org, Some(model)))?;
    Ok(Followed::ReadAgain(off))
}

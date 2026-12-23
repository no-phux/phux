//! How many requests one caller may make while their answers must be kept.
//!
//! A request that may be sent again is only safe while its [`Receipt`] is
//! there. So none younger than [`YOUNG_MS`] is ever dropped, however many
//! there are ([`Model::prune_receipts`]), and [`Young`] is what keeps their
//! number down: a caller with too many is told when to try again, and nobody
//! else notices.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};

use thiserror::Error;

use super::ids::{BlockRef, HostKey};
use super::model::Model;
use super::ops::{Caller, Command, Receipt, leaves_receipt};
use super::party::Evidence;
use super::request::Op;
use crate::activation::Stamp;
use crate::actor::PrincipalId;

/// How long every receipt is kept, whatever their number.
pub const YOUNG_MS: u64 = 2 * 60 * 60 * 1000;

/// The most young receipts one caller may have.
pub const YOUNG_PER_CALLER: usize = 10_000;

/// The most all callers of one other host may have together. That host says
/// who they are, so it could name a new one each time.
pub const YOUNG_PER_HOST: usize = 40_000;

/// How many of either are kept for closing, stopping and undoing, so that
/// whoever has a script that runs wild can still stop it.
pub const KEPT_FOR_STOPPING: usize = 1_000;

/// How far the clock may go back before what was noted is noted anew. Two
/// requests can ask for the time in one order and come here in the other.
const JITTER_MS: u64 = 60_000;

/// The caller has asked for too much lately. Nothing was done, and the same
/// request may be sent again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("too many requests in the last two hours; nothing was done")]
pub struct Busy {
    /// When there is room for this request again.
    pub until: Stamp,
}

/// Whoever asks. One who comes through another host is somebody else than one
/// of the same name here.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Who {
    via: Option<HostKey>,
    asks: Asks,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Asks {
    Block(BlockRef),
    Principal(PrincipalId, Option<PrincipalId>),
}

impl Who {
    fn of(caller: &Caller) -> Self {
        Self::new(caller.via(), caller.block, &caller.actor)
    }

    fn new(via: Option<HostKey>, block: Option<BlockRef>, actor: &crate::Actor) -> Self {
        let principal = || {
            let actor = actor.clone();
            Asks::Principal(actor.principal, actor.on_behalf_of)
        };
        Self {
            via,
            asks: block.map_or_else(principal, Asks::Block),
        }
    }
}

/// Every receipt younger than [`YOUNG_MS`], by who asked.
///
/// The server asks [`Self::admit`] before [`super::apply`], and tells
/// [`Self::note`] once the request is stored.
#[derive(Debug, Default)]
pub struct Young {
    /// The oldest first.
    all: VecDeque<(Stamp, Who)>,
    /// The same times, by caller and by host. None is empty.
    callers: HashMap<Who, VecDeque<Stamp>>,
    hosts: HashMap<HostKey, VecDeque<Stamp>>,
}

impl Young {
    /// Those of a model that was just read.
    #[must_use]
    pub fn of(model: &Model, now: Stamp) -> Self {
        let mut young = Self::default();
        for (_, operation) in model.receipts_by_age() {
            if let Some(receipt) = model.receipt(operation) {
                young.note(receipt, now);
            }
        }
        young
    }

    /// Whether `caller` may make this request now. One that was answered
    /// before always may, and so may the server and whoever only reports.
    ///
    /// # Errors
    ///
    /// [`Busy`]; the request is not to be carried out.
    pub fn admit(
        &mut self,
        model: &Model,
        command: &Command,
        caller: &Caller,
        now: Stamp,
    ) -> Result<(), Busy> {
        let is_free = caller.actor.principal == PrincipalId::System
            || !leaves_receipt(&command.op)
            || model.receipt(command.operation).is_some();
        if is_free {
            return Ok(());
        }
        self.pass(now);
        let kept = if stops(&command.op) {
            0
        } else {
            KEPT_FOR_STOPPING
        };
        let own = self.callers.get(&Who::of(caller));
        let host = caller.via().and_then(|host| self.hosts.get(&host));
        let own = room(own, YOUNG_PER_CALLER - kept);
        let host = room(host, YOUNG_PER_HOST - kept);
        own.max(host).map_or(Ok(()), |until| Err(Busy { until }))
    }

    /// A request was carried out and this is stored.
    pub fn note(&mut self, receipt: &Receipt, now: Stamp) {
        self.pass(now);
        // A time that has not come yet is a clock that was put back.
        let at = receipt.at.min(now);
        if receipt.actor.principal == PrincipalId::System || is_over(at, now) {
            return;
        }
        let who = Who::new(receipt.via, receipt.block, &receipt.actor);
        if let Some(host) = who.via {
            self.hosts.entry(host).or_default().push_back(at);
        }
        self.callers.entry(who.clone()).or_default().push_back(at);
        self.all.push_back((at, who));
    }

    /// Let go of what is no longer young.
    fn pass(&mut self, now: Stamp) {
        let last = self.all.back().map(|(at, _)| at.as_millis());
        if last.is_some_and(|last| last > now.as_millis().saturating_add(JITTER_MS)) {
            let own = self.callers.values_mut().chain(self.hosts.values_mut());
            let all = self.all.iter_mut().map(|(at, _)| at);
            for at in own.flatten().chain(all) {
                *at = (*at).min(now);
            }
        }
        while let Some((_, who)) = self.all.pop_front_if(|(at, _)| is_over(*at, now)) {
            if let Some(host) = who.via {
                drop_first(self.hosts.entry(host));
            }
            drop_first(self.callers.entry(who));
        }
    }
}

const fn is_over(at: Stamp, now: Stamp) -> bool {
    at.as_millis().saturating_add(YOUNG_MS) <= now.as_millis()
}

fn drop_first<K>(entry: Entry<'_, K, VecDeque<Stamp>>) {
    if let Entry::Occupied(mut entry) = entry {
        entry.get_mut().pop_front();
        if entry.get().is_empty() {
            entry.remove();
        }
    }
}

/// When there are fewer than `most` of `times`. None when there are now.
fn room(times: Option<&VecDeque<Stamp>>, most: usize) -> Option<Stamp> {
    let times = times?;
    let too_many = times.len().checked_sub(most)?;
    let at = times.get(too_many)?;
    Some(Stamp(at.as_millis().saturating_add(YOUNG_MS)))
}

/// Whether a request ends something or takes something back.
const fn stops(op: &Op) -> bool {
    matches!(
        op,
        Op::Close { .. } | Op::UndoClose { .. } | Op::StopRun { .. } | Op::Undo { .. }
    )
}

impl Caller {
    /// The host that passed the request on, if one did.
    #[must_use]
    pub const fn via(&self) -> Option<HostKey> {
        match &self.evidence {
            Evidence::Relayed { by } => Some(*by),
            _ => None,
        }
    }
}

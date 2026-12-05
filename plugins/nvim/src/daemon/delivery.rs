//! Serialized physical targets. A generation-tagged Neovim SafeState is the
//! processing fence; no synthetic key may terminate a user's mapping prefix.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::budget::Permit;
use crate::input::Event;

pub(super) const PROGRESS_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct Batch {
    pub pane: u32,
    pub win: Option<i64>,
    pub events: VecDeque<Event>,
    pub _permits: Vec<Permit>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Action {
    Select(i64),
    Send(u32, Event),
    Fence(u64),
    Refused(u32, &'static str),
    Stop(&'static str),
}

#[derive(Default, PartialEq)]
enum Stage {
    #[default]
    Start,
    Select,
    Selected,
    Send,
    Sent,
    Arm,
    Arming,
    Waiting,
}

#[derive(Default)]
pub(super) struct Delivery {
    pending: VecDeque<Batch>,
    active: Option<Batch>,
    /// Keep reservations for already submitted continuations until SafeState.
    retired: Vec<Batch>,
    stage: Stage,
    /// Fixed for the whole editing unit, never renewed by continuations.
    started: Option<Instant>,
    /// Bind fast mode replies to the active transaction's incarnation.
    group: u64,
    /// Submission serial versus the serial covered by the current arm. A late
    /// SafeState is insufficient if more owning input was submitted after arm.
    input_epoch: u64,
    armed_epoch: u64,
    /// Correlates the Lua SafeState notification with its specific arm RPC.
    sequence: u64,
    seen: bool,
}

impl Delivery {
    pub fn push(&mut self, batch: Batch) {
        self.pending.push_back(batch);
    }

    pub fn expired(&self, now: Instant) -> bool {
        self.started
            .is_some_and(|start| now.duration_since(start) >= PROGRESS_TIMEOUT)
    }

    pub fn group(&self) -> u64 {
        self.group
    }

    pub fn cancel(&mut self) -> Vec<u32> {
        self.stage = Stage::Start;
        self.started = None;
        self.active
            .take()
            .into_iter()
            .chain(self.pending.drain(..))
            .chain(self.retired.drain(..))
            .map(|b| b.pane)
            .collect()
    }

    pub fn target(&self) -> Option<(u32, i64)> {
        let batch = self.active.as_ref()?;
        Some((batch.pane, batch.win?))
    }

    pub fn next(&mut self) -> Option<Action> {
        match self.stage {
            Stage::Start => self.start(),
            Stage::Select => self.select(),
            Stage::Send => self.send(),
            Stage::Arm => Some(self.arm()),
            _ => None,
        }
    }

    fn start(&mut self) -> Option<Action> {
        self.active = self.pending.pop_front();
        let batch = self.active.as_ref()?;
        if batch.win.is_none() {
            return self.refuse("no live window at admission");
        }
        self.started = Some(Instant::now());
        self.group += 1;
        self.select()
    }

    fn select(&mut self) -> Option<Action> {
        if self.active.as_ref()?.events.is_empty() {
            self.finish_active();
            return self.start();
        }
        self.stage = Stage::Selected;
        Some(Action::Select(self.active.as_ref()?.win?))
    }

    fn finish_active(&mut self) {
        self.active = None;
        self.retired.clear();
        self.started = None;
        self.stage = Stage::Start;
    }

    fn send(&mut self) -> Option<Action> {
        let batch = self.active.as_mut()?;
        let event = batch.events.pop_front()?;
        self.input_epoch += 1;
        self.stage = Stage::Sent;
        Some(Action::Send(batch.pane, event))
    }

    fn arm(&mut self) -> Action {
        self.sequence += 1;
        self.armed_epoch = self.input_epoch;
        self.seen = false;
        self.stage = Stage::Arming;
        Action::Fence(self.sequence)
    }

    pub fn response(&mut self, ok: bool) -> Option<Action> {
        if !ok {
            return self.failed_response();
        }
        match self.stage {
            Stage::Selected => self.stage = Stage::Send,
            Stage::Sent => self.stage = Stage::Arm,
            Stage::Arming => self.stage = Stage::Waiting,
            _ => return None,
        }
        self.finish_fence();
        None
    }

    fn failed_response(&mut self) -> Option<Action> {
        if self.stage == Stage::Arming {
            return Some(Action::Stop("processing fence failed"));
        }
        if self.stage == Stage::Sent {
            let batch = self.active.as_mut()?;
            batch.events.clear();
            self.stage = Stage::Arm;
            return Some(Action::Refused(
                batch.pane,
                "input handler failed; batch remainder refused",
            ));
        }
        self.refuse("Neovim rejected targeted delivery")
    }

    pub fn fenced(&mut self, sequence: u64) {
        if sequence != self.sequence {
            return;
        }
        if matches!(self.stage, Stage::Arming | Stage::Waiting) {
            self.seen = true;
            self.finish_fence();
        }
    }

    fn finish_fence(&mut self) {
        if self.stage != Stage::Waiting {
            return;
        }
        if self.input_epoch != self.armed_epoch {
            self.stage = Stage::Arm;
        } else if self.seen {
            self.stage = Stage::Select;
        }
    }

    pub fn awaiting_fence(&self) -> bool {
        matches!(self.stage, Stage::Arm | Stage::Arming | Stage::Waiting)
    }

    /// Only a fast mode probe proving a blocking prefix/operator/completion may
    /// call this. Peers stay queued; owner keys may complete the unfinished unit.
    pub fn continuation(&mut self) -> Option<(u32, String)> {
        if !self.awaiting_fence() || !self.has_continuation() {
            return None;
        }
        let pane = self.active.as_ref()?.pane;
        let key = self.continuation_key()?;
        self.input_epoch += 1; // invalidate EVERY older SafeState, even in flight
        self.finish_fence();
        Some((pane, key))
    }

    pub fn has_continuation(&self) -> bool {
        let Some(active) = &self.active else {
            return false;
        };
        if !active.events.is_empty() {
            return key_front(active).is_some();
        }
        self.owned_pending_index()
            .and_then(|index| key_front(&self.pending[index]))
            .is_some()
    }

    fn owned_pending_index(&self) -> Option<usize> {
        let (pane, win) = self.target()?;
        self.pending
            .iter()
            .position(|batch| batch.pane == pane && batch.win == Some(win))
    }

    fn continuation_key(&mut self) -> Option<String> {
        if !self.active.as_ref()?.events.is_empty() {
            return pop_key(self.active.as_mut()?);
        }
        let index = self.owned_pending_index()?;
        let batch = self.pending.get_mut(index)?;
        let key = pop_key(batch)?;
        if batch.events.is_empty() {
            self.retired.push(self.pending.remove(index)?);
        }
        // A non-key tail stays at its ORIGINAL queue position, behind peers.
        Some(key)
    }

    pub fn refuse(&mut self, why: &'static str) -> Option<Action> {
        let pane = self.active.as_ref()?.pane;
        self.finish_active();
        Some(Action::Refused(pane, why))
    }
}

fn key_front(batch: &Batch) -> Option<&String> {
    match batch.events.front()? {
        Event::Key(key) => Some(key),
        _ => None,
    }
}

fn pop_key(batch: &mut Batch) -> Option<String> {
    key_front(batch)?;
    match batch.events.pop_front()? {
        Event::Key(key) => Some(key),
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests;

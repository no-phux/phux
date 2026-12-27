//! What waits for a client's writer, and what of it goes first.

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

use bytes::BytesMut;
use tokio::sync::mpsc;

use super::{BEHIND_BYTES, Out, Queued, Turn, Typed};

/// Most bytes written at once, so that many small messages are one write. A
/// part of a picture comes on top.
const WRITE_BYTES: usize = 64 * 1024;

/// The writer's end.
#[derive(Debug)]
pub(in crate::server2) struct Written {
    recv: mpsc::UnboundedReceiver<Queued>,
    /// What the view typed into shows, unless something that it may have to do
    /// with waits. A letter goes before what other views put out, of which there
    /// can be a lot when the client is slow.
    first: VecDeque<Queued>,
    /// What goes next, in the order it came.
    soon: VecDeque<Queued>,
    /// So much of that holds back what is typed into.
    holding: usize,
    /// Pictures, and what comes after one in its view. Everything else
    /// overtakes them: a large picture in one view holds up no key in another.
    /// The views take turns, so nor does it hold up a small picture there and
    /// the keys behind that.
    later: VecDeque<VecDeque<Queued>>,
    /// What forwards carry, one piece at a time behind all that.
    last_of_all: VecDeque<Queued>,
    waits: Rc<Cell<usize>>,
    pictures: Rc<Cell<usize>>,
    carried: Rc<Cell<usize>>,
    typed: Rc<Cell<Option<Typed>>>,
    own: Rc<Cell<usize>>,
    /// What was typed into when what waits was sorted.
    sorted_for: Option<Typed>,
    last: Rc<Cell<bool>>,
    is_cut: Rc<Cell<bool>>,
    /// Bytes of pictures that were taken and not written yet.
    taken: usize,
    /// The same of what forwards carry.
    taken_last: usize,
    /// And of the view typed into.
    taken_own: usize,
    /// Where each message of the last batch ends in it.
    ends: Vec<usize>,
}

impl Written {
    pub(super) fn new(recv: mpsc::UnboundedReceiver<Queued>, out: &Out) -> Self {
        Self {
            recv,
            first: VecDeque::new(),
            soon: VecDeque::new(),
            holding: 0,
            later: VecDeque::new(),
            last_of_all: VecDeque::new(),
            waits: out.waits.clone(),
            pictures: out.pictures.clone(),
            carried: out.carried.clone(),
            typed: out.typed.clone(),
            own: out.own.clone(),
            sorted_for: None,
            last: out.last.clone(),
            is_cut: out.is_cut.clone(),
            taken: 0,
            taken_last: 0,
            taken_own: 0,
            ends: Vec::new(),
        }
    }

    /// Put what to write next into `batch`, once there is something. `false`
    /// when nothing more comes.
    pub(in crate::server2) async fn fill(&mut self, batch: &mut BytesMut) -> bool {
        let waits = [&self.first, &self.soon, &self.last_of_all];
        if waits.iter().all(|line| line.is_empty()) && self.later.is_empty() {
            let next = if self.last.get() {
                self.recv.try_recv().ok()
            } else {
                self.recv.recv().await
            };
            match next {
                Some(first) => self.sort(first),
                None => return false,
            }
        }
        self.pull(batch)
    }

    /// The same for what is there now. `false` when nothing is.
    pub(in crate::server2) fn pull(&mut self, batch: &mut BytesMut) -> bool {
        let had = batch.len();
        self.ends.clear();
        self.take_in();
        if self.is_cut.get() {
            self.first.clear();
            self.later.clear();
            self.last_of_all.clear();
            let last = self.soon.len().saturating_sub(1);
            self.soon.drain(..last);
        }
        while batch.len() < WRITE_BYTES
            && let Some(next) = self.first.pop_front()
        {
            self.write(&next, batch);
        }
        // One at least each time, or a busy view would keep it back forever. What
        // holds back the view typed into waits for all that came before it there.
        while let Some(next) = self.soon.front()
            && (self.first.is_empty() || !self.holds(next))
            && let Some(next) = self.soon.pop_front()
        {
            self.holding -= usize::from(self.holds(&next));
            self.write(&next, batch);
            if batch.len() >= WRITE_BYTES {
                break;
            }
        }
        // The same.
        let next = self.later.iter().position(|line| self.may_go(line));
        if let Some(mut line) = next.and_then(|at| self.later.remove(at)) {
            while self.may_go(&line)
                && let Some(next) = line.pop_front()
            {
                self.write(&next, batch);
                if next.turn == Turn::Picture {
                    break;
                }
            }
            if !line.is_empty() {
                self.later.push_back(line);
            }
        }
        if let Some(piece) = self.last_of_all.pop_front() {
            self.write(&piece, batch);
        }
        batch.len() > had
    }

    /// Whether the next of a line behind a picture may go: nothing older waits
    /// that is for the same view, or that may be about it.
    fn may_go(&self, line: &VecDeque<Queued>) -> bool {
        line.front().is_some_and(|next| {
            let mut waits = self.first.iter().chain(&self.soon);
            let of = next.about.view();
            !waits.any(|one| {
                one.nth < next.nth && one.about.view().is_none_or(|view| Some(view) == of)
            })
        })
    }

    fn write(&mut self, next: &Queued, batch: &mut BytesMut) {
        batch.extend_from_slice(&next.frame);
        self.ends.push(batch.len());
        match next.turn {
            Turn::Soon if self.is_own(next) => self.taken_own += next.frame.len(),
            Turn::Soon => {}
            Turn::Picture => self.taken += next.frame.len(),
            Turn::Last => self.taken_last += next.frame.len(),
        }
    }

    /// Sort what came. Once someone types elsewhere, what waits already too: for
    /// the first letter it would else be in the way.
    fn take_in(&mut self) {
        let is_elsewhere = self.sorted_for != self.typed.get();
        if is_elsewhere {
            self.sorted_for = self.typed.get();
            self.holding = 0;
            // What went first had to stay behind none of the others.
            let first = std::mem::take(&mut self.first);
            let soon = std::mem::take(&mut self.soon);
            // A picture of the same view that waits came after them.
            for queued in first.into_iter().chain(soon) {
                self.line_up(queued);
            }
        }
        while let Ok(more) = self.recv.try_recv() {
            self.sort(more);
        }
        if is_elsewhere {
            let waits = self.first.iter().chain(&self.soon);
            let waits = waits.chain(self.later.iter().flatten());
            let own = waits.filter(|next| next.turn == Turn::Soon && self.is_own(next));
            self.own.set(own.map(|next| next.frame.len()).sum());
        }
    }

    fn sort(&mut self, queued: Queued) {
        let of = queued.about.view();
        let is_its = |view: &&mut VecDeque<Queued>| {
            of.is_some() && view.front().and_then(|held| held.about.view()) == of
        };
        if queued.turn == Turn::Last {
            self.last_of_all.push_back(queued);
            return;
        }
        match self.later.iter_mut().find(is_its) {
            Some(view) => view.push_back(queued),
            None if queued.turn == Turn::Picture => self.later.push_back(VecDeque::from([queued])),
            None => self.line_up(queued),
        }
    }

    /// Put it behind what came before it and goes before pictures.
    fn line_up(&mut self, queued: Queued) {
        if self.holding == 0 && self.is_own(&queued) {
            self.first.push_back(queued);
        } else {
            self.holding += usize::from(self.holds(&queued));
            self.soon.push_back(queued);
        }
    }

    /// Whether it is for the view typed into.
    fn is_own(&self, queued: &Queued) -> bool {
        let typed = self.sorted_for.map(|typed| typed.view);
        typed.is_some() && queued.about.view() == typed
    }

    /// Whether the view typed into has to stay behind it.
    fn holds(&self, queued: &Queued) -> bool {
        self.sorted_for
            .is_some_and(|typed| queued.about.holds(typed))
    }

    /// Where each message of the last batch ends in it.
    pub(in crate::server2) fn ends(&self) -> &[usize] {
        &self.ends
    }

    /// So much was written. Whether so little waits now that views can go on.
    pub(in crate::server2) fn wrote(&mut self, bytes: usize) -> bool {
        let taken = std::mem::take(&mut self.taken);
        self.pictures.set(self.pictures.get().saturating_sub(taken));
        self.waits.set(self.waits.get().saturating_sub(bytes));
        let taken = std::mem::take(&mut self.taken_last);
        self.carried.set(self.carried.get().saturating_sub(taken));
        let taken = std::mem::take(&mut self.taken_own);
        self.own.set(self.own.get().saturating_sub(taken));
        self.waits.get() - self.carried.get() < BEHIND_BYTES / 4
    }
}

#[cfg(test)]
mod tests;

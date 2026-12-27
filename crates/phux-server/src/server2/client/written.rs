//! What waits for a client's writer, and what of it goes first.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use bytes::BytesMut;
use phux_protocol::ids::StreamId;
use tokio::sync::mpsc;

use super::{BEHIND_BYTES, Out, Queued, Turn, Typed};

/// Most bytes written at once, so that many small messages are one write. A
/// part of a picture comes on top.
const WRITE_BYTES: usize = 64 * 1024;

/// After so much of one view another has its turn, when one waits.
const VIEW_BYTES: usize = WRITE_BYTES / 4;

/// The writer's end.
#[derive(Debug)]
pub(in crate::server2) struct Written {
    recv: mpsc::UnboundedReceiver<Queued>,
    /// What the view typed into shows, unless something that it may have to do
    /// with waits. A letter goes before what other views put out, of which there
    /// can be a lot when the client is slow.
    first: VecDeque<Queued>,
    /// What the other views show. They take turns, so that one that puts out a
    /// lot holds up none that says little.
    turns: VecDeque<VecDeque<Queued>>,
    /// What may be about more than one view, and all that came after the first
    /// of that, in the order it came.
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
    views: Rc<RefCell<HashMap<StreamId, usize>>>,
    /// What was typed into when what waits was sorted.
    sorted_for: Option<Typed>,
    last: Rc<Cell<bool>>,
    is_cut: Rc<Cell<bool>>,
    /// Bytes of pictures that were taken and not written yet.
    taken: usize,
    /// The same of what forwards carry.
    taken_last: usize,
    /// And of each view, besides its pictures.
    taken_views: Vec<(StreamId, usize)>,
    /// Where each message of the last batch ends in it.
    ends: Vec<usize>,
}

impl Written {
    pub(super) fn new(recv: mpsc::UnboundedReceiver<Queued>, out: &Out) -> Self {
        Self {
            recv,
            first: VecDeque::new(),
            turns: VecDeque::new(),
            soon: VecDeque::new(),
            holding: 0,
            later: VecDeque::new(),
            last_of_all: VecDeque::new(),
            waits: out.waits.clone(),
            pictures: out.pictures.clone(),
            carried: out.carried.clone(),
            typed: out.typed.clone(),
            views: out.views.clone(),
            sorted_for: None,
            last: out.last.clone(),
            is_cut: out.is_cut.clone(),
            taken: 0,
            taken_last: 0,
            taken_views: Vec::new(),
            ends: Vec::new(),
        }
    }

    /// Put what to write next into `batch`, once there is something. `false`
    /// when nothing more comes.
    pub(in crate::server2) async fn fill(&mut self, batch: &mut BytesMut) -> bool {
        let messages = [&self.first, &self.soon, &self.last_of_all];
        let lines = [&self.turns, &self.later];
        if messages.iter().all(|line| line.is_empty()) && lines.iter().all(|all| all.is_empty()) {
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
            self.turns.clear();
            self.later.clear();
            self.last_of_all.clear();
            let last = self.soon.len().saturating_sub(1);
            self.soon.drain(..last);
        }
        // One turn at least each time, or a busy view would keep the others back
        // forever.
        loop {
            while batch.len() < WRITE_BYTES
                && let Some(next) = self.first.pop_front()
            {
                self.write(&next, batch);
            }
            if !self.take_turn(batch) || batch.len() >= WRITE_BYTES {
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

    /// Write what the view shows whose turn it is or, once all of that is
    /// written, what came behind it. `false` when nothing may go.
    fn take_turn(&mut self, batch: &mut BytesMut) -> bool {
        if let Some(mut line) = self.turns.pop_front() {
            let most = WRITE_BYTES.min(batch.len() + VIEW_BYTES);
            while let Some(next) = line.pop_front() {
                self.write(&next, batch);
                if batch.len() >= most {
                    break;
                }
            }
            if !line.is_empty() {
                self.turns.push_back(line);
            }
            return true;
        }
        // What holds back the view typed into waits for all that came before it
        // there.
        let may_go = |next: &Queued| self.first.is_empty() || !self.holds(next);
        if !self.soon.front().is_some_and(may_go) {
            return false;
        }
        let Some(next) = self.soon.pop_front() else {
            return false;
        };
        self.holding -= usize::from(self.holds(&next));
        self.write(&next, batch);
        while self
            .soon
            .front()
            .is_some_and(|next| next.about.view().is_some())
            && let Some(next) = self.soon.pop_front()
        {
            self.holding -= usize::from(self.holds(&next));
            self.show(next);
        }
        true
    }

    /// Whether the next of a line behind a picture may go: nothing older waits
    /// that is for the same view, or that may be about it.
    fn may_go(&self, line: &VecDeque<Queued>) -> bool {
        line.front().is_some_and(|next| {
            let waits = self.first.iter().chain(self.turns.iter().flatten());
            let mut waits = waits.chain(&self.soon);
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
            Turn::Soon => {
                let view = next.about.view();
                self.taken_views
                    .extend(view.map(|view| (view, next.frame.len())));
            }
            Turn::Picture => self.taken += next.frame.len(),
            Turn::Last => self.taken_last += next.frame.len(),
        }
    }

    /// Sort what came. Once someone types elsewhere, what waits already too: for
    /// the first letter it would else be in the way.
    fn take_in(&mut self) {
        if self.sorted_for != self.typed.get() {
            self.sorted_for = self.typed.get();
            self.holding = 0;
            // What went first had to stay behind none of the others.
            let turns = std::mem::take(&mut self.turns);
            let first = std::mem::take(&mut self.first);
            let soon = std::mem::take(&mut self.soon);
            // A picture of the same view that waits came after them.
            for queued in turns.into_iter().flatten().chain(first).chain(soon) {
                self.line_up(queued);
            }
        }
        while let Ok(more) = self.recv.try_recv() {
            self.sort(more);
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
        let is_first = self.holding == 0 && self.is_own(&queued);
        if is_first || self.soon.is_empty() && queued.about.view().is_some() {
            self.show(queued);
        } else {
            self.holding += usize::from(self.holds(&queued));
            self.soon.push_back(queued);
        }
    }

    /// Put it behind what its view shows already.
    fn show(&mut self, queued: Queued) {
        if self.is_own(&queued) {
            self.first.push_back(queued);
            return;
        }
        let is_its = |line: &&mut VecDeque<Queued>| {
            line.front().is_some_and(|next| next.about == queued.about)
        };
        match self.turns.iter_mut().find(is_its) {
            Some(line) => line.push_back(queued),
            None => self.turns.push_back(VecDeque::from([queued])),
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
        let mut views = self.views.borrow_mut();
        for (view, taken) in self.taken_views.drain(..) {
            let left = views.remove(&view).unwrap_or(0).saturating_sub(taken);
            if left > 0 {
                views.insert(view, left);
            }
        }
        drop(views);
        self.waits.get() - self.carried.get() < BEHIND_BYTES / 4
    }
}

#[cfg(test)]
mod tests;

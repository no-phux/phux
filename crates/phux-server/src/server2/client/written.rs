//! What waits for a client's writer, and what of it goes first.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use bytes::BytesMut;
use phux_protocol::ids::StreamId;
use tokio::sync::mpsc;

use super::{BEHIND_BYTES, Out, Queued, Turn};

/// Most bytes written at once, so that many small messages are one write. A
/// part of a picture comes on top.
const WRITE_BYTES: usize = 64 * 1024;

/// After so much of one view another has its turn, when one waits.
const VIEW_BYTES: usize = WRITE_BYTES / 4;

/// The writer's end.
#[derive(Debug)]
pub(in crate::server2) struct Written {
    recv: mpsc::UnboundedReceiver<Queued>,
    /// What each view shows, besides that. The one typed into goes first: a
    /// letter overtakes what other views put out, of which there can be a lot
    /// when the client is slow. The others take turns, so that one that puts out
    /// a lot holds up none that says little.
    turns: VecDeque<VecDeque<Queued>>,
    /// What may be about more than one view. It keeps its place among what
    /// those show.
    soon: VecDeque<Queued>,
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
    typed: Rc<Cell<Option<StreamId>>>,
    views: Rc<RefCell<HashMap<StreamId, usize>>>,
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
            turns: VecDeque::new(),
            soon: VecDeque::new(),
            later: VecDeque::new(),
            last_of_all: VecDeque::new(),
            waits: out.waits.clone(),
            pictures: out.pictures.clone(),
            carried: out.carried.clone(),
            typed: out.typed.clone(),
            views: out.views.clone(),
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
        let messages = [&self.soon, &self.last_of_all];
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
        while let Ok(more) = self.recv.try_recv() {
            self.sort(more);
        }
        if self.is_cut.get() {
            self.turns.clear();
            self.later.clear();
            self.last_of_all.clear();
            let last = self.soon.len().saturating_sub(1);
            self.soon.drain(..last);
        }
        loop {
            if batch.len() < WRITE_BYTES {
                self.take_turn(true, WRITE_BYTES, batch);
            }
            // One of each at least each time, or a busy view would keep them back
            // forever.
            while self.tell(batch) && batch.len() < WRITE_BYTES {
                self.take_turn(true, WRITE_BYTES, batch);
            }
            let most = WRITE_BYTES.min(batch.len() + VIEW_BYTES);
            if !self.take_turn(false, most, batch) || batch.len() >= WRITE_BYTES {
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

    /// Write what a view shows, the one typed into or the next of the others,
    /// until `batch` has `most`. `false` when nothing may go.
    fn take_turn(&mut self, is_own: bool, most: usize, batch: &mut BytesMut) -> bool {
        let next = self.turns.iter().position(|line| {
            line.front().is_some_and(|next| {
                (next.about.view() == self.typed.get()) == is_own && next.nth < self.held_from(next)
            })
        });
        let Some(mut line) = next.and_then(|at| self.turns.remove(at)) else {
            return false;
        };
        let held = line.front().map_or(0, |next| self.held_from(next));
        while let Some(next) = line.pop_front_if(|next| next.nth < held) {
            self.write(&next, batch);
            if batch.len() >= most {
                break;
            }
        }
        if !line.is_empty() {
            self.turns.push_back(line);
        }
        true
    }

    /// What its view shows from here on waits for something else.
    fn held_from(&self, next: &Queued) -> u64 {
        let mut soon = self.soon.iter();
        let holds = soon.find(|one| one.about.goes_with(next.about));
        holds.map_or(u64::MAX, |one| one.nth)
    }

    /// Write the next that may be about more than one view, once those have
    /// what came before it. `false` when it waits.
    fn tell(&mut self, batch: &mut BytesMut) -> bool {
        let mut lines = self.turns.iter().filter_map(VecDeque::front);
        let next = self.soon.pop_front_if(|next| {
            !lines.any(|one| one.nth < next.nth && one.about.goes_with(next.about))
        });
        if let Some(next) = &next {
            self.write(next, batch);
        }
        next.is_some()
    }

    /// Whether the next of a line behind a picture may go: nothing older waits
    /// that is for the same view, or that may be about it.
    fn may_go(&self, line: &VecDeque<Queued>) -> bool {
        line.front().is_some_and(|next| {
            let mut waits = self.turns.iter().flatten().chain(&self.soon);
            !waits.any(|one| one.nth < next.nth && one.about.goes_with(next.about))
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
            None if of.is_some() => match self.turns.iter_mut().find(is_its) {
                Some(view) => view.push_back(queued),
                None => self.turns.push_back(VecDeque::from([queued])),
            },
            None => self.soon.push_back(queued),
        }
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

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
        // One at least each time, or a busy view would keep it back forever.
        while let Some(next) = self.soon.pop_front() {
            self.holding -= usize::from(self.holds(&next));
            self.write(&next, batch);
            if batch.len() >= WRITE_BYTES {
                break;
            }
        }
        // The same.
        let is_next = |view: &VecDeque<Queued>| {
            let of = view.front().and_then(|next| next.about.view());
            let mut before = self.first.iter().chain(&self.soon);
            !before.any(|held| held.about.view() == of)
        };
        let next = self.later.iter().position(is_next);
        if let Some(mut view) = next.and_then(|at| self.later.remove(at)) {
            while let Some(next) = view.pop_front() {
                self.write(&next, batch);
                if next.turn == Turn::Picture {
                    break;
                }
            }
            if !view.is_empty() {
                self.later.push_back(view);
            }
        }
        if let Some(piece) = self.last_of_all.pop_front() {
            self.write(&piece, batch);
        }
        batch.len() > had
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
mod tests {
    use bytes::{Bytes, BytesMut};
    use phux_core::block::BlockKey;
    use phux_protocol::ids::StreamId;
    use phux_protocol::v2::server::{BlockResult, EventSent, Output, ToClient};
    use phux_protocol::v2::{self as wire, Change, Data, Event, Extra, FromServer, Opaque, Open};
    use phux_protocol::wire::framing::split_frame;

    use super::{BEHIND_BYTES, Out, WRITE_BYTES, Written};

    fn piece(request_id: u32, bytes: usize) -> BlockResult {
        BlockResult {
            request_id,
            result: Opaque::new("a/1", vec![0; bytes]),
            operation: None,
        }
    }

    fn view(number: u64) -> StreamId {
        StreamId::new(number).unwrap_or_else(|| unreachable!("0 is no view"))
    }

    const BLOCK: BlockKey = BlockKey::from_bytes([2; 16]);

    /// Output `seq` of a view.
    fn output(stream: u64, seq: u64, bytes: usize) -> Output {
        Output {
            stream: view(stream),
            cut: 1,
            seq,
            bytes: Data(Bytes::from(vec![0; bytes])),
        }
    }

    fn event(block: BlockKey) -> EventSent {
        let block = wire::BlockKey::from_bytes(*block.as_bytes());
        let at = wire::Stamp(1);
        EventSent {
            host: wire::HostKey::from_bytes([1; 16]),
            session: None,
            view: None,
            live: Some(1),
            event: Box::new(Event {
                change: Open::Known(Change::Finished { block, at }),
                extra: Extra::default(),
            }),
            body: None,
            more: None,
            operation: None,
        }
    }

    /// The next batch: each output as its view and number, and 0 for the rest.
    fn next(written: &mut Written) -> Vec<(u64, u64)> {
        let mut batch = BytesMut::new();
        if written.pull(&mut batch) {
            written.wrote(batch.len());
        }
        let mut all = Vec::new();
        while let Ok(Some(frame)) = split_frame(&mut batch) {
            all.push(match FromServer::decode(&frame.freeze()) {
                Ok(FromServer::Client(ToClient::Output(it))) => (it.stream.get(), it.seq),
                _ => (0, 0),
            });
        }
        all
    }

    /// Be it the first letter. Who types elsewhere then finds the same there.
    #[test]
    fn a_letter_goes_before_what_other_views_put_out() {
        let (out, mut written) = Out::new();
        for seq in 1..=12 {
            out.say(output(1, seq, WRITE_BYTES / 4));
        }
        out.say(event(BlockKey::from_bytes([1; 16])));
        assert_eq!(next(&mut written), [(1, 1), (1, 2), (1, 3), (1, 4)]);
        out.types_into(view(2), BLOCK);
        out.say(output(2, 1, 1));
        assert_eq!(next(&mut written)[..2], [(2, 1), (1, 5)]);
        out.types_into(view(1), BlockKey::from_bytes([1; 16]));
        out.say(output(2, 2, 1));
        out.say(output(1, 13, 1));
        let rest = [next(&mut written), next(&mut written)].concat();
        assert_eq!(
            rest,
            [(1, 9), (1, 10), (1, 11), (1, 12), (0, 0), (2, 2), (1, 13)]
        );
    }

    /// An answer, a change of the tree and what is told of its own block keep
    /// their place, before it and behind it.
    #[test]
    fn a_letter_stays_in_order_with_what_may_be_about_it() {
        for about in [ToClient::from(piece(1, 1)), event(BLOCK).into()] {
            let (out, mut written) = Out::new();
            out.types_into(view(2), BLOCK);
            out.say(output(1, 1, 1));
            out.say(output(2, 1, 1));
            out.say(about);
            out.say(output(2, 2, 1));
            out.say(output(1, 2, 1));
            let all = [(2, 1), (1, 1), (0, 0), (2, 2), (1, 2)];
            assert_eq!(next(&mut written), all);
        }
    }

    /// It would wait for the rest of the picture forever if that began after it.
    #[test]
    fn a_picture_stays_behind_what_came_before_it() {
        let (out, mut written) = Out::new();
        for seq in 1..=5 {
            out.say(output(1, seq, WRITE_BYTES / 4));
        }
        out.say(output(3, 1, 1));
        out.say_picture(output(3, 2, 1));
        assert_eq!(next(&mut written).len(), 4);
        out.types_into(view(2), BLOCK);
        out.say(output(2, 1, 1));
        let all = [(2, 1), (1, 5), (3, 1), (3, 2)];
        assert_eq!(next(&mut written), all);
    }

    /// Whoever types where a lot comes out does not stop the other views.
    #[test]
    fn the_others_go_on_while_someone_types() {
        let (out, mut written) = Out::new();
        out.types_into(view(2), BLOCK);
        for seq in 1..=9 {
            out.say(output(1, seq, 1));
        }
        for seq in 1..=9 {
            out.say(output(2, 2 * seq - 1, WRITE_BYTES));
            out.say(output(2, 2 * seq, WRITE_BYTES));
            assert_eq!(next(&mut written), [(2, seq), (1, seq)]);
        }
    }

    /// The view typed into goes on when the others stop, and stops too when it
    /// has as much, or all of them twice that, wherever someone types then.
    #[test]
    fn what_waits_for_a_client_that_does_not_read_is_bounded() {
        let (out, _written) = Out::new();
        out.say(output(1, 1, BEHIND_BYTES));
        out.types_into(view(2), BLOCK);
        assert!(out.is_behind(view(1)) && !out.is_behind(view(2)));
        out.say(output(2, 1, BEHIND_BYTES));
        assert!(out.is_behind(view(2)));
        out.types_into(view(3), BLOCK);
        assert!(out.is_behind(view(3)));
    }

    fn numbers(batch: &mut BytesMut) -> Vec<u32> {
        let mut numbers = Vec::new();
        while let Ok(Some(frame)) = split_frame(batch) {
            let frame: Bytes = frame.freeze();
            let message = phux_protocol::v2::FromServer::decode(&frame);
            if let Ok(phux_protocol::v2::FromServer::Client(ToClient::BlockResult(one))) = message {
                numbers.push(one.request_id);
            }
        }
        numbers
    }

    /// So a key waits for one piece at most, and no view stops because of a copy.
    #[test]
    fn what_a_forward_carries_waits_for_all_else() {
        let (out, mut written) = Out::new();
        for number in 1..=3 {
            out.say_last(piece(number, BEHIND_BYTES));
        }
        out.say(piece(10, 1));
        assert!(!out.is_behind(view(1)) && !out.is_full());
        let mut batch = BytesMut::new();
        assert!(written.pull(&mut batch));
        let first = batch.len();
        assert_eq!(numbers(&mut batch), [10, 1]);
        assert!(written.wrote(first));
        out.say(piece(11, 1));
        assert!(written.pull(&mut batch));
        assert_eq!(numbers(&mut batch), [11, 2]);
    }
}

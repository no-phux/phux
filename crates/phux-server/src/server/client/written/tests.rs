use bytes::{Bytes, BytesMut};
use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::server::{BlockResult, EventSent, Output, Pong, ToClient};
use phux_protocol::v2::{self as wire, Change, Data, Event, Extra, FromServer, Opaque, Open};
use phux_protocol::wire::framing::split_frame;

use super::super::About;
use crate::policy::Revocation;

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

/// The block that a view shows.
fn block(of: u64) -> BlockKey {
    BlockKey::from_bytes([u8::try_from(of).unwrap_or(0); 16])
}

/// A client with some views.
fn views() -> (Out, Written) {
    let (out, written) = Out::new();
    for of in 1..=4 {
        out.shows(view(of), block(of));
    }
    (out, written)
}

/// What a view shows is about this.
fn its(of: u64) -> About {
    About::View(view(of), wire::BlockKey::from_bytes(*block(of).as_bytes()))
}

/// Output `seq` of a view.
fn output(stream: u64, seq: u64, bytes: usize) -> Output {
    Output {
        stream: view(stream),
        cut: 1,
        seq,
        bytes: Data(Bytes::from(vec![0; bytes])),
    }
}

fn event(number: u64, block: BlockKey) -> EventSent {
    let block = wire::BlockKey::from_bytes(*block.as_bytes());
    let at = wire::Stamp(1);
    EventSent {
        host: wire::HostKey::from_bytes([1; 16]),
        session: None,
        view: None,
        live: Some(number),
        event: Box::new(Event {
            change: Open::Known(Change::Finished { block, at }),
            extra: Extra::default(),
        }),
        body: None,
        more: None,
        operation: None,
    }
}

/// The next batch: each output as its view and number, the rest as 0 and its.
fn next(written: &mut Written) -> Vec<(u64, u64)> {
    let mut batch = BytesMut::new();
    if written.pull(&mut batch) {
        written.wrote(batch.len());
    }
    let mut all = Vec::new();
    while let Ok(Some(frame)) = split_frame(&mut batch) {
        all.push(match FromServer::decode(&frame.freeze()) {
            Ok(FromServer::Client(ToClient::Output(it))) => (it.stream.get(), it.seq),
            Ok(FromServer::Client(ToClient::BlockResult(it))) => (0, it.request_id.into()),
            Ok(FromServer::Client(ToClient::EventSent(it))) => (0, it.live.unwrap_or(0)),
            Ok(FromServer::Client(ToClient::Pong(it))) => (0, it.nonce),
            other => unreachable!("{other:?}"),
        });
    }
    all
}

/// Be it the first letter. Who types elsewhere then finds the same there.
#[test]
fn a_letter_goes_before_what_other_views_put_out() {
    let (out, mut written) = views();
    for seq in 1..=12 {
        out.say(output(1, seq, WRITE_BYTES / 4));
    }
    out.say(event(1, block(1)));
    assert_eq!(next(&mut written), [(1, 1), (1, 2), (1, 3), (1, 4)]);
    out.types_into(view(2));
    out.say(output(2, 1, 1));
    assert_eq!(next(&mut written)[..2], [(2, 1), (1, 5)]);
    out.types_into(view(1));
    out.say(output(2, 2, 1));
    out.say(output(1, 13, 1));
    let rest = [next(&mut written), next(&mut written)].concat();
    assert_eq!(
        rest,
        [(1, 9), (1, 10), (1, 11), (1, 12), (0, 1), (2, 2), (1, 13)]
    );
}

/// A client at another computer asks that now and then, also while it types.
#[test]
fn a_letter_does_not_wait_for_the_answer_to_a_ping() {
    let (out, mut written) = views();
    out.types_into(view(2));
    for seq in 1..=12 {
        out.say(output(1, seq, WRITE_BYTES / 4));
    }
    out.say(Pong { nonce: 1 });
    out.say(output(2, 1, 1));
    assert_eq!(next(&mut written)[..2], [(2, 1), (0, 1)]);
}

/// Also where nobody types.
#[test]
fn a_view_that_says_little_goes_beside_one_that_says_a_lot() {
    let (out, mut written) = views();
    for seq in 1..=12 {
        out.say(output(1, seq, WRITE_BYTES / 4));
    }
    out.say(output(3, 1, 1));
    out.say(output(3, 2, 1));
    let all = [(1, 1), (3, 1), (3, 2), (1, 2), (1, 3)];
    assert_eq!(next(&mut written)[..5], all);
}

/// An answer, a change of the tree and what is told of its own block keep
/// their place, before it and behind it. Only that of its own block goes before
/// what other views show.
#[test]
fn a_letter_stays_in_order_with_what_may_be_about_it() {
    let answer = [(2, 1), (1, 1), (0, 1), (2, 2), (1, 2)];
    let told = [(2, 1), (0, 1), (2, 2), (1, 1), (1, 2)];
    for (about, all) in [
        (ToClient::from(piece(1, 1)), answer),
        (event(1, block(2)).into(), told),
    ] {
        let (out, mut written) = views();
        out.types_into(view(2));
        out.say(output(1, 1, 1));
        out.say(output(2, 1, 1));
        out.say(about);
        out.say(output(2, 2, 1));
        out.say(output(1, 2, 1));
        assert_eq!(next(&mut written), all);
    }
}

/// It would wait for the rest of the picture forever if that began after it.
#[test]
fn a_picture_stays_behind_what_came_before_it() {
    let (out, mut written) = views();
    for seq in 1..=5 {
        out.say(output(1, seq, WRITE_BYTES / 4));
    }
    out.say(piece(1, 1));
    out.say(output(3, 1, 1));
    out.say_picture(output(3, 2, 1));
    assert_eq!(next(&mut written).len(), 4);
    out.types_into(view(2));
    out.say(output(2, 1, 1));
    let all = [(1, 5), (0, 1), (2, 1), (3, 1), (3, 2)];
    assert_eq!(next(&mut written), all);
}

/// One view alone fills a batch at a time too, so that what comes meanwhile
/// does not wait for all of it.
#[test]
fn one_view_alone_leaves_room_for_what_comes_meanwhile() {
    for typed in [1, 2] {
        let (out, mut written) = views();
        out.types_into(view(typed));
        for seq in 1..=3 {
            out.say(output(1, seq, WRITE_BYTES / 2));
        }
        assert_eq!(next(&mut written), [(1, 1), (1, 2)]);
        out.types_into(view(3));
        out.say(output(3, 1, 1));
        assert_eq!(next(&mut written), [(3, 1), (1, 3)]);
        assert_eq!(next(&mut written), []);
        assert!(out.views.borrow().0.is_empty() && out.waits.get() == 0);
    }
}

/// Also when just one thing waits.
#[test]
fn a_client_that_is_cut_hears_only_why() {
    for waits in 0..=2 {
        let (out, mut written) = views();
        for seq in 1..=waits {
            out.say(output(1, seq, 1));
        }
        out.cut(Revocation::Revoked);
        out.say(output(1, 9, 1));
        let mut batch = BytesMut::new();
        assert!(written.pull(&mut batch));
        let first = split_frame(&mut batch).ok().flatten();
        let first = first.map(|frame| FromServer::decode(&frame.freeze()));
        assert!(
            matches!(first, Some(Ok(FromServer::Client(ToClient::Detached(_))))),
            "{first:?}"
        );
        assert!(batch.is_empty() && !written.pull(&mut batch));
    }
}

/// Also when what is typed into fills more than one batch.
#[test]
fn a_full_batch_keeps_the_order_too() {
    let (out, mut written) = views();
    out.types_into(view(2));
    for seq in 1..=3 {
        out.say(output(2, seq, WRITE_BYTES));
    }
    out.say(piece(1, 1));
    out.say(output(2, 4, 1));
    let all: Vec<_> = (0..4).flat_map(|_| next(&mut written)).collect();
    assert_eq!(all, [(2, 1), (2, 2), (2, 3), (0, 1), (2, 4)]);
}

/// A number below `below`, always the same ones for a seed.
fn any(state: &mut u64, below: u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1);
    (*state >> 33) % below
}

/// Something that was said: what `next` calls it, and what it is about.
struct Said {
    name: (u64, u64),
    about: About,
    is_picture: bool,
    /// It is a picture, or waited behind one of its view when it was said.
    is_behind: bool,
}

/// What was said of `all`, and what was written of it, in that order.
#[derive(Default)]
struct Line {
    said: Vec<Said>,
    had: Vec<(u64, u64)>,
    /// So many batches in turn left out what a view would show next.
    left_out: [usize; 3],
}

impl Line {
    fn says(&mut self, name: (u64, u64), about: About, is_picture: bool) {
        let waits = |one: &Said| !self.had.contains(&one.name);
        let mut before = self.said.iter().filter(|one| one.about == about);
        let is_behind = is_picture || before.any(|one| one.is_behind && waits(one));
        self.said.push(Said {
            name,
            about,
            is_picture,
            is_behind,
        });
    }

    /// Each view has its turn once all three had one, unless it waits for a
    /// picture or for what may be about it.
    fn has(&mut self, batch: Vec<(u64, u64)>, seed: u64) {
        for (of, left_out) in (1..).zip(&mut self.left_out) {
            let mut waits = self
                .said
                .iter()
                .filter(|said| !self.had.contains(&said.name));
            let next = waits.find(|said| said.about.goes_with(its(of)));
            let may = next.filter(|said| said.about.view().is_some() && !said.is_picture);
            let is_out = may.is_some_and(|said| !batch.contains(&said.name));
            *left_out = if is_out { *left_out + 1 } else { 0 };
            assert!(*left_out < 3, "seed {seed}: view {of} waits");
        }
        self.had.extend(batch);
    }

    /// Whether the one at `before` may be written after the later `after`.
    fn may_swap(&self, before: usize, after: &Said) -> bool {
        let said = &self.said[before];
        match (said.about, after.about) {
            (About::View(one, _), About::View(other, _)) => one != other,
            (About::Block(block), About::View(_, shown)) => shown != block,
            (About::View(_, shown), About::Block(block)) if shown != block => true,
            (About::View(..), About::Link) | (About::Link, About::View(..)) => true,
            // All else goes before a picture and what its view says after it.
            (About::View(..), _) => said.is_behind,
            (About::Any | About::Block(_) | About::Link, _) => false,
        }
    }

    fn check(&self, seed: u64) {
        assert_eq!(self.had.len(), self.said.len(), "seed {seed}");
        let place = |said: &Said| self.had.iter().position(|had| *had == said.name);
        for (at, after) in self.said.iter().enumerate() {
            for (nth, before) in self.said[..at].iter().enumerate() {
                assert!(
                    place(before) < place(after) || self.may_swap(nth, after),
                    "seed {seed}: {:?} before {:?}",
                    after.name,
                    before.name
                );
            }
        }
    }
}

/// One of the many ways in which things are said, typed into and written.
fn goes_on(seed: u64) {
    let mut state = seed;
    let (out, mut written) = views();
    let mut line = Line::default();
    // A view that is behind says nothing. With that little waits, and with it
    // seldom more than fits a batch.
    let heeds = seed.is_multiple_of(2);
    for number in 1..=40 {
        let of = any(&mut state, 3) + 1;
        let sizes = [1, WRITE_BYTES / 3, WRITE_BYTES];
        let bytes = sizes[usize::try_from(any(&mut state, 3)).unwrap_or(0)];
        let what = any(&mut state, 10);
        let message = match what {
            0 => piece(u32::try_from(number).unwrap_or(0), 1).into(),
            1 => event(number, block(of)).into(),
            9 => Pong { nonce: number }.into(),
            2 => {
                out.types_into(view(of));
                continue;
            }
            3 | 4 => {
                line.has(next(&mut written), seed);
                continue;
            }
            _ if heeds && out.is_behind(view(of)) => continue,
            _ => ToClient::from(output(of, number, bytes)),
        };
        let about = out.about(&message);
        let name = (about.view().map_or(0, StreamId::get), number);
        line.says(name, about, false);
        out.say(message);
        if what == 5 {
            // That was where a large picture begins, and here is the picture.
            let number = 100 + number;
            line.says((of, number), about, true);
            out.say_picture(output(of, number, bytes));
        }
        let waits = out.waits.get() - out.pictures.get();
        // The last one fits, however large, and answers always do.
        let most = 2 * BEHIND_BYTES + WRITE_BYTES + 40 * 256;
        assert!(!heeds || waits <= most, "seed {seed}: {waits} bytes wait");
    }
    loop {
        let more = next(&mut written);
        if more.is_empty() {
            break;
        }
        line.has(more, seed);
    }
    line.check(seed);
    let left = [&out.waits, &out.pictures].map(|bytes| bytes.get());
    assert_eq!(left, [0; 2], "seed {seed}");
    assert!(out.views.borrow().0.is_empty(), "seed {seed}");
}

/// Everything comes, no more waits than may, and only what has nothing to do
/// with a message is overtaken by it.
#[test]
fn nothing_is_lost_or_out_of_order_whatever_happens() {
    for seed in 1..=1_000 {
        goes_on(seed);
    }
}

/// Whoever types where a lot comes out does not stop the other views.
#[test]
fn the_others_go_on_while_someone_types() {
    let (out, mut written) = views();
    out.types_into(view(2));
    for seq in 1..=9 {
        out.say(output(1, seq, 1));
    }
    for seq in 1..=9 {
        out.say(output(2, 2 * seq - 1, WRITE_BYTES));
        out.say(output(2, 2 * seq, WRITE_BYTES));
        assert_eq!(next(&mut written), [(2, seq), (1, seq)]);
    }
}

/// The view typed into goes on when the others stop, and so does one with
/// little that waits. It stops too when it has as much, and all of them when
/// twice that waits, wherever someone types then.
#[test]
fn what_waits_for_a_client_that_does_not_read_is_bounded() {
    let (out, _written) = views();
    out.say(output(1, 1, BEHIND_BYTES));
    out.types_into(view(2));
    assert!(out.is_behind(view(1)) && !out.is_behind(view(2)));
    assert!(!out.is_behind(view(3)));
    out.say(output(3, 1, BEHIND_BYTES / 16));
    assert!(out.is_behind(view(3)));
    out.say(output(2, 1, BEHIND_BYTES));
    assert!(out.is_behind(view(2)) && out.is_behind(view(4)));
    out.types_into(view(3));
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
    let (out, mut written) = views();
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

//! What a linked creator said and the registry has not heard yet.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use phux_core::block::{BlockKey, RunId};
use phux_resource::creator::{
    Answered, Body, Cut, CutWhy, FromCreator, Item, Report, Reported, RunAt, Tag, ToCore,
};
use tokio::sync::Notify;

use super::behind::Behind;
use super::{QUEUED_BYTES, QUEUED_MESSAGES};

/// Most chunks of one stream that wait, and their bytes. What goes over that
/// is dropped, and the stream starts over from a new picture.
///
/// This and [`STREAM_BYTES`] are estimates, not measured. The server's log
/// names the block ("starts over"), once a minute for one creator at most.
pub const STREAM_CHUNKS: usize = 256;

/// See [`STREAM_CHUNKS`]. An estimate too.
pub const STREAM_BYTES: usize = 1024 * 1024;

/// How often the log says that a stream starts over.
const LOG_EVERY: Duration = Duration::from_secs(60);

/// What a linked creator said and the registry has not heard yet.
///
/// It is bounded. A stream that says too much starts over from a new picture,
/// and of a snapshot, a state or what is saved only the newest is there. Everything else has to
/// arrive: a creator that says more of it than fits is given up, as a program
/// that sends more than its credit is.
#[derive(Debug, Clone)]
pub struct Said(pub(super) Arc<Queue>);

impl Said {
    /// Wait until the creator said something more, for
    /// [`super::Registry::listen`]. `false` once it said more than fits: its
    /// connection is over then ([`super::Registry::disconnected`]).
    pub async fn more(&self) -> bool {
        loop {
            let added = self.0.added.notified();
            {
                let mut waiting = self.0.lock();
                if std::mem::take(&mut waiting.is_new) {
                    return true;
                }
                if waiting.is_over {
                    return false;
                }
            }
            added.await;
        }
    }

    /// The next message the registry can take. While nothing can be stored
    /// (`may_store` is false, or `held` waits for that) it is one that needs
    /// no storing and does not depend on one that does.
    pub(super) fn take(&self, may_store: bool, held: Option<&ToCore>) -> Option<ToCore> {
        let mut waiting = self.0.lock();
        let next = waiting.next(may_store && held.is_none(), held)?;
        let message = waiting.take(next);
        drop(waiting);
        self.0.taken.notify_waiters();
        message
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.lock().messages.is_empty()
    }
}

type StreamKey = (BlockKey, RunId, Tag);

#[derive(Debug, Default)]
pub(super) struct Queue {
    waiting: Mutex<Waiting>,
    added: Notify,
    taken: Notify,
    blanked: Notify,
}

#[derive(Debug, Default)]
struct Waiting {
    messages: VecDeque<Entry>,
    /// Messages that have to arrive, and their bytes.
    count: usize,
    bytes: usize,
    /// It said something since the server last looked.
    is_new: bool,
    /// It said more than fits.
    is_over: bool,
    streams: BTreeMap<StreamKey, Stream>,
    /// Streams that need a new picture and nobody was asked for one yet.
    blank: VecDeque<(RunAt, Tag)>,
    /// When the log last said that a stream starts over.
    logged: Option<Instant>,
}

#[derive(Debug)]
struct Entry {
    message: ToCore,
    size: usize,
    stream: Option<StreamKey>,
}

/// What waits of one stream.
#[derive(Debug, Default)]
struct Stream {
    chunks: usize,
    bytes: usize,
    /// Set while it waits for a picture.
    blank: Option<Blank>,
}

/// A stream that lost something.
#[derive(Debug, Default)]
struct Blank {
    /// What came since, as far as it fits. The picture may already have it.
    since: VecDeque<(u64, Body)>,
    bytes: usize,
    /// The last chunk there was.
    last: u64,
}

impl Blank {
    fn add(&mut self, seq: u64, body: Body) {
        self.last = seq;
        self.bytes += body.len();
        self.since.push_back((seq, body));
        if self.since.len() > STREAM_CHUNKS || self.bytes > STREAM_BYTES {
            // The next picture is newer than all of it, or is asked for again.
            self.since.clear();
            self.bytes = 0;
        }
    }
}

impl Waiting {
    fn next(&self, may_store: bool, held: Option<&ToCore>) -> Option<usize> {
        let mut behind = Behind::default();
        if let Some(held) = held {
            behind.add(held);
        }
        self.messages.iter().position(|entry| {
            let is_next = may_store || behind.lets_pass(&entry.message);
            if !is_next {
                behind.add(&entry.message);
            }
            is_next
        })
    }

    fn take(&mut self, at: usize) -> Option<ToCore> {
        let entry = self.messages.remove(at)?;
        let Some(key) = entry.stream else {
            self.count -= 1;
            self.bytes -= entry.size;
            return Some(entry.message);
        };
        if let Some(stream) = self.streams.get_mut(&key) {
            stream.chunks -= 1;
            stream.bytes -= entry.size;
            if stream.chunks == 0 && stream.blank.is_none() {
                self.streams.remove(&key);
            }
        }
        Some(entry.message)
    }

    fn add(&mut self, message: ToCore) {
        let size = size_of(&message);
        if let Some(what) = replaced_by(&message) {
            // Only the newest counts.
            let mut waiting = self.messages.iter();
            let old = waiting.position(|entry| replaced_by(&entry.message).as_ref() == Some(&what));
            if let Some(old) = old.and_then(|old| self.messages.remove(old)) {
                self.count -= 1;
                self.bytes -= old.size;
            }
        }
        let is_full =
            self.count >= QUEUED_MESSAGES || (self.bytes > 0 && self.bytes + size > QUEUED_BYTES);
        self.is_over |= is_full;
        if !self.is_over {
            self.count += 1;
            self.bytes += size;
            self.messages.push_back(Entry {
                message,
                size,
                stream: None,
            });
        }
    }

    fn add_to_stream(&mut self, at: RunAt, output: &Tag, item: Item, size: usize) {
        let key = (at.block, at.run, output.clone());
        let stream = self.streams.entry(key.clone()).or_default();
        stream.chunks += 1;
        stream.bytes += size;
        let report = Report::BlockOutput {
            output: output.clone(),
            item,
        };
        self.messages.push_back(Entry {
            message: ToCore::Reported(Reported { at, report }),
            size,
            stream: Some(key),
        });
    }

    /// Drop what waits of a stream and a picture after `after` replaces. The
    /// changes that lead up to it without a gap stay: it has what they did,
    /// but not what they asked for, such as a copy.
    fn clear_before(&mut self, key: &StreamKey, after: u64) {
        let (mut next, mut chunks, mut bytes) = (Some(after), 0, 0);
        let mut kept = VecDeque::with_capacity(self.messages.len());
        while let Some(entry) = self.messages.pop_back() {
            if entry.stream.as_ref() == Some(key) {
                if next.is_none() || chunk_of(&entry.message) != next {
                    continue;
                }
                next = next.and_then(|seq| seq.checked_sub(1));
                chunks += 1;
                bytes += entry.size;
            }
            kept.push_front(entry);
        }
        self.messages = kept;
        if let Some(stream) = self.streams.get_mut(key) {
            (stream.chunks, stream.bytes) = (chunks, bytes);
        }
    }

    /// Drop what waits of a stream.
    fn clear(&mut self, key: &StreamKey) {
        self.messages
            .retain(|entry| entry.stream.as_ref() != Some(key));
        if let Some(stream) = self.streams.get_mut(key) {
            stream.chunks = 0;
            stream.bytes = 0;
        }
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something was said.
    fn tell(&self) {
        self.lock().is_new = true;
        self.added.notify_one();
    }

    pub(super) fn add(&self, message: ToCore) {
        self.lock().add(message);
        self.tell();
    }

    /// The next change of a stream.
    pub(super) fn add_chunk(&self, at: RunAt, output: &Tag, seq: u64, body: Body) {
        let key = (at.block, at.run, output.clone());
        let mut waiting = self.lock();
        let stream = waiting.streams.entry(key.clone()).or_default();
        if let Some(blank) = &mut stream.blank {
            blank.add(seq, body);
            return;
        }
        let size = body.len();
        if stream.chunks < STREAM_CHUNKS && stream.bytes + size <= STREAM_BYTES {
            waiting.add_to_stream(at, output, Item::Chunk { seq, body }, size);
            drop(waiting);
            self.tell();
            return;
        }
        stream.blank = Some(Blank {
            last: seq,
            ..Blank::default()
        });
        waiting.clear(&key);
        waiting.blank.push_back((at, output.clone()));
        let logged = waiting.logged;
        let is_news = logged.is_none_or(|at| at.elapsed() >= LOG_EVERY);
        if is_news {
            waiting.logged = Some(Instant::now());
        }
        drop(waiting);
        self.blanked.notify_one();
        if is_news {
            let block = at.block;
            tracing::warn!(%block, %output, "it says more than fits and starts over");
        }
    }

    /// A new picture the creator gives by itself. It is newer than anything
    /// that waits, and replaces an older picture.
    pub(super) fn add_cut(&self, at: RunAt, output: &Tag, why: CutWhy, cut: Cut) {
        let key = (at.block, at.run, output.clone());
        let mut waiting = self.lock();
        waiting.clear_before(&key, cut.after);
        if let Some(stream) = waiting.streams.get_mut(&key) {
            stream.blank = None;
        }
        let size = cut.body.len();
        waiting.add_to_stream(at, output, Item::Cut { why, cut }, size);
        drop(waiting);
        self.tell();
    }

    /// Go on with a stream from the picture that was asked for. Whether that
    /// is done: a picture that is older than what was dropped is no use.
    pub(super) fn start_over(&self, at: RunAt, output: &Tag, cut: Cut) -> bool {
        let key = (at.block, at.run, output.clone());
        let mut waiting = self.lock();
        let stream = waiting.streams.get_mut(&key);
        let Some(blank) = stream.and_then(|stream| stream.blank.as_mut()) else {
            // It started over by itself meanwhile.
            return true;
        };
        blank.since.retain(|(seq, _)| *seq > cut.after);
        let is_joined = match blank.since.front() {
            Some((next, _)) => *next == cut.after + 1,
            None => blank.last <= cut.after,
        };
        if !is_joined {
            return false;
        }
        let since = std::mem::take(&mut blank.since);
        if let Some(stream) = waiting.streams.get_mut(&key) {
            stream.blank = None;
        }
        let size = cut.body.len();
        let why = CutWhy::Restarted;
        waiting.add_to_stream(at, output, Item::Cut { why, cut }, size);
        for (seq, body) in since {
            let size = body.len();
            waiting.add_to_stream(at, output, Item::Chunk { seq, body }, size);
        }
        drop(waiting);
        self.tell();
        true
    }

    /// The run is over, and no picture of the stream will come.
    pub(super) fn forget(&self, at: RunAt, output: &Tag) {
        let key = (at.block, at.run, output.clone());
        let mut waiting = self.lock();
        let stream = waiting.streams.get(&key);
        if stream.is_some_and(|stream| stream.chunks == 0) {
            waiting.streams.remove(&key);
        }
    }

    pub(super) fn next_blank(&self) -> Option<(RunAt, Tag)> {
        self.lock().blank.pop_front()
    }

    /// Wait until a stream needs a picture, or [`Self::wake_painter`].
    pub(super) async fn blanked(&self) {
        self.blanked.notified().await;
    }

    pub(super) fn wake_painter(&self) {
        self.blanked.notify_one();
    }

    /// Wait until half of the queue is free.
    pub(super) async fn has_room(&self) {
        loop {
            let taken = self.taken.notified();
            if self.lock().count <= QUEUED_MESSAGES / 2 {
                return;
            }
            taken.await;
        }
    }
}

/// The number of a change.
const fn chunk_of(message: &ToCore) -> Option<u64> {
    match message {
        ToCore::Reported(Reported {
            report:
                Report::BlockOutput {
                    item: Item::Chunk { seq, .. },
                    ..
                },
            ..
        }) => Some(*seq),
        _ => None,
    }
}

/// What a message says all there is to say of, so that an older one no longer
/// counts.
#[derive(Debug, PartialEq, Eq)]
enum Newest<'a> {
    Snapshot(RunAt, &'a Tag),
    Status(RunAt),
    Kept(RunAt),
}

const fn replaced_by(message: &ToCore) -> Option<Newest<'_>> {
    let ToCore::Reported(Reported { at, report }) = message else {
        return None;
    };
    match report {
        Report::BlockOutput {
            output,
            item: Item::Snapshot(_),
        } => Some(Newest::Snapshot(*at, output)),
        Report::BlockStatus(_) => Some(Newest::Status(*at)),
        Report::BlockKeep { .. } => Some(Newest::Kept(*at)),
        _ => None,
    }
}

/// About what a message takes in memory.
fn size_of(message: &ToCore) -> usize {
    let body = match message {
        ToCore::Reported(reported) => match &reported.report {
            Report::BlockOutput { item, .. } => match item {
                Item::Chunk { body, .. } => body.len(),
                Item::Cut { cut, .. } => cut.body.len(),
                Item::Record(record) => record.body.len(),
                Item::Snapshot(value) => value.body.len(),
            },
            Report::BlockKeep { saved } => saved.bytes.len(),
            Report::BlockEvent { body, .. } => body.bytes.len(),
            _ => 0,
        },
        ToCore::Said(said) => match said {
            FromCreator::BlockResult {
                answer: Answered::Ok(result),
                ..
            } => result.0.bytes.len(),
            FromCreator::BlockCut {
                answer: Answered::Ok(cut),
                ..
            } => cut.body.len(),
            FromCreator::BlockSaved {
                answer: Answered::Ok(Some(saved)),
                ..
            } => saved.0.bytes.len(),
            _ => 0,
        },
    };
    body + 256
}

#[cfg(test)]
mod tests {
    use phux_core::block::CreatorGeneration;

    use super::*;

    const AT: RunAt = RunAt {
        block: BlockKey::from_bytes([1; 16]),
        run: RunId(1),
        generation: CreatorGeneration(1),
    };

    const LAST: u64 = STREAM_CHUNKS as u64 + 1;

    fn tag(text: &str) -> Tag {
        Tag::new(text).unwrap_or_else(|error| panic!("{error}"))
    }

    fn cut(after: u64) -> Cut {
        Cut {
            format: tag("text/plain"),
            size: None,
            after,
            leaves_out: false,
            body: Body::default(),
        }
    }

    /// A stream that said one more than fits.
    fn blank() -> (Queue, Tag) {
        let queue = Queue::default();
        let screen = tag("screen");
        for seq in 1..=LAST {
            queue.add_chunk(AT, &screen, seq, Body::default());
        }
        assert!(queue.next_blank().is_some());
        assert!(queue.lock().take(0).is_none());
        (queue, screen)
    }

    /// What waits, a picture by what it is after and a chunk by its number.
    fn waiting(queue: &Queue) -> Vec<(bool, u64)> {
        let mut all = Vec::new();
        let next = || queue.lock().take(0);
        while let Some(ToCore::Reported(said)) = next() {
            match said.report {
                Report::BlockOutput {
                    item: Item::Cut { cut, .. },
                    ..
                } => all.push((true, cut.after)),
                Report::BlockOutput {
                    item: Item::Chunk { seq, .. },
                    ..
                } => all.push((false, seq)),
                _ => {}
            }
        }
        all
    }

    #[test]
    fn a_picture_older_than_what_was_dropped_is_no_use() {
        let (queue, screen) = blank();
        assert!(!queue.start_over(AT, &screen, cut(LAST - 1)));
        assert_eq!(waiting(&queue), []);
        assert!(queue.start_over(AT, &screen, cut(LAST)));
        assert_eq!(waiting(&queue), [(true, LAST)]);
    }

    #[test]
    fn what_came_after_the_picture_follows_it() {
        let (queue, screen) = blank();
        for seq in LAST + 1..=LAST + 3 {
            queue.add_chunk(AT, &screen, seq, Body::default());
        }
        assert!(queue.start_over(AT, &screen, cut(LAST + 1)));
        let expected = [(true, LAST + 1), (false, LAST + 2), (false, LAST + 3)];
        assert_eq!(waiting(&queue), expected);
        queue.add_chunk(AT, &screen, LAST + 4, Body::default());
        assert_eq!(waiting(&queue), [(false, LAST + 4)]);
    }

    /// Only the newest picture waits, after every change that leads up to it.
    #[test]
    fn what_a_picture_stands_for_is_still_heard_before_it() {
        let queue = Queue::default();
        let screen = tag("screen");
        for seq in 1..=2 {
            queue.add_chunk(AT, &screen, seq, Body::default());
        }
        queue.add_cut(AT, &screen, CutWhy::Resized, cut(2));
        queue.add_chunk(AT, &screen, 3, Body::default());
        queue.add_cut(AT, &screen, CutWhy::Resized, cut(3));
        queue.add_chunk(AT, &screen, 4, Body::default());
        let expected = [(false, 1), (false, 2), (false, 3), (true, 3), (false, 4)];
        assert_eq!(waiting(&queue), expected);
        assert!(queue.lock().streams.is_empty());

        // Something is missing between these and the picture.
        queue.add_chunk(AT, &screen, 5, Body::default());
        queue.add_cut(AT, &screen, CutWhy::Restarted, cut(7));
        assert_eq!(waiting(&queue), [(true, 7)]);
    }

    fn about(block: u8, report: Report) -> ToCore {
        let at = RunAt {
            block: BlockKey::from_bytes([block; 16]),
            ..AT
        };
        ToCore::Reported(Reported { at, report })
    }

    fn event(block: u8) -> ToCore {
        let name = tag("event");
        let body = phux_core::block::Opaque {
            format: name.as_str().into(),
            bytes: bytes::Bytes::new(),
        };
        about(block, Report::BlockEvent { name, body })
    }

    /// While nothing can be stored, what is taken is only what depends on
    /// nothing that waits for that, in its order.
    #[test]
    fn nothing_passes_what_decides_whose_run_it_is() {
        let said = Said(Arc::new(Queue::default()));
        let all = [
            event(1),
            about(2, Report::BlockLost),
            event(2),
            event(3),
            event(1),
        ];
        for message in all {
            said.0.add(message);
        }
        let taken = |may_store, held: Option<&ToCore>| {
            std::iter::from_fn(|| said.take(may_store, held)).collect::<Vec<_>>()
        };
        // One of these already waits to be stored.
        let held = about(3, Report::BlockLost);
        assert_eq!(taken(true, Some(&held)), [event(1), event(1)]);
        assert_eq!(taken(false, None), [event(3)]);
        assert_eq!(taken(true, None), [about(2, Report::BlockLost), event(2)]);
        // Before it is registered, it may say nothing.
        said.0.add(ToCore::Said(FromCreator::CreatorRegister {
            declaration: serde_json::Value::Null,
            proof: None,
        }));
        said.0.add(event(1));
        assert_eq!(taken(false, None), []);
        assert_eq!(taken(true, None).len(), 2);
    }

    #[test]
    fn of_a_state_only_the_newest_waits() {
        let said = Said(Arc::new(Queue::default()));
        for _ in 0..2 * QUEUED_MESSAGES {
            said.0.add(about(
                1,
                Report::BlockStatus(phux_resource::creator::Status::default()),
            ));
        }
        said.0.add(about(
            2,
            Report::BlockStatus(phux_resource::creator::Status::default()),
        ));
        assert!(!said.0.lock().is_over);
        assert_eq!(said.0.lock().messages.len(), 2);
    }
}

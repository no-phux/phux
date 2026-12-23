//! What a linked creator said and the registry has not heard yet.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phux_core::block::{BlockKey, RunId};
use phux_resource::creator::{
    Answered, Body, Cut, CutWhy, FromCreator, Item, Report, Reported, RunAt, Tag, ToCore,
};
use tokio::sync::Notify;

use super::{QUEUED_BYTES, QUEUED_MESSAGES};

/// Most chunks of one stream that wait, and their bytes. What goes over that
/// is dropped, and the stream starts over from a new picture.
pub const STREAM_CHUNKS: usize = 256;

/// See [`STREAM_CHUNKS`].
pub const STREAM_BYTES: usize = 1024 * 1024;

/// What a linked creator said and the registry has not heard yet.
///
/// It is bounded. A stream that says too much starts over from a new picture,
/// and a snapshot is only ever there once, the newest. Everything else has to
/// arrive: a creator that says more of it than fits is given up, as a program
/// that sends more than its credit is.
#[derive(Debug, Clone)]
pub struct Said(pub(super) Arc<Queue>);

impl Said {
    /// The next message, for [`super::Registry::hear`]. Take one only while
    /// [`super::Registry::takes_more`] says so. `None` once the creator said
    /// more than fits: its connection is over then
    /// ([`super::Registry::disconnected`]).
    pub async fn next(&self) -> Option<ToCore> {
        loop {
            let added = self.0.added.notified();
            {
                let mut waiting = self.0.lock();
                if let Some(message) = waiting.take() {
                    self.0.taken.notify_waiters();
                    return Some(message);
                }
                if waiting.is_over {
                    return None;
                }
            }
            added.await;
        }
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
    /// It said more than fits.
    is_over: bool,
    streams: BTreeMap<StreamKey, Stream>,
    /// Streams that need a new picture and nobody was asked for one yet.
    blank: VecDeque<(RunAt, Tag)>,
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
    fn take(&mut self) -> Option<ToCore> {
        let entry = self.messages.pop_front()?;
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
        if let Some((at, output)) = snapshot_of(&message) {
            // Only the newest value of a snapshot counts.
            let old = self.messages.iter().position(|entry| {
                let of = snapshot_of(&entry.message);
                of.is_some_and(|(of, name)| (of, name) == (at, output))
            });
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

    pub(super) fn add(&self, message: ToCore) {
        self.lock().add(message);
        self.added.notify_one();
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
            self.added.notify_one();
            return;
        }
        stream.blank = Some(Blank {
            last: seq,
            ..Blank::default()
        });
        waiting.clear(&key);
        waiting.blank.push_back((at, output.clone()));
        drop(waiting);
        self.blanked.notify_one();
    }

    /// A new picture the creator gives by itself. It is newer than anything
    /// that waits.
    pub(super) fn add_cut(&self, at: RunAt, output: &Tag, why: CutWhy, cut: Cut) {
        let key = (at.block, at.run, output.clone());
        let mut waiting = self.lock();
        waiting.clear(&key);
        if let Some(stream) = waiting.streams.get_mut(&key) {
            stream.blank = None;
        }
        let size = cut.body.len();
        waiting.add_to_stream(at, output, Item::Cut { why, cut }, size);
        drop(waiting);
        self.added.notify_one();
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
        self.added.notify_one();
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

const fn snapshot_of(message: &ToCore) -> Option<(RunAt, &Tag)> {
    let ToCore::Reported(Reported { at, report }) = message else {
        return None;
    };
    match report {
        Report::BlockOutput {
            output,
            item: Item::Snapshot(_),
        } => Some((*at, output)),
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
        assert!(queue.lock().take().is_none());
        (queue, screen)
    }

    /// What waits, a picture by what it is after and a chunk by its number.
    fn waiting(queue: &Queue) -> Vec<(bool, u64)> {
        let mut all = Vec::new();
        let next = || queue.lock().take();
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
}

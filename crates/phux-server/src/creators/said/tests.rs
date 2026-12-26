use phux_core::block::CreatorGeneration;
use phux_resource::creator::FromCreator;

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

//! What the contract itself allocates for a plain key: nothing.
//!
//! Alone in its binary, because the count is of the whole process.

#![allow(clippy::unwrap_used, reason = "integration tests")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use phux_perf::alloc::{self, Counting};
use phux_resource::creator::{
    Body, Credits, Encoded, FastInput, FastPort, Inline, Input, InputAct, InputClass, InputEncoder,
    InputError, LaneGuard, NotQueued, Tag, TypedLine,
};

#[global_allocator]
static ALLOC: Counting = Counting::system();

/// Writes by adding to a number, so every allocation counted is the
/// contract's own.
#[derive(Debug, Default)]
struct Nothing(Arc<AtomicU64>);

impl FastInput for Nothing {
    fn classify(&self, _: &Input) -> InputClass {
        InputClass {
            act: InputAct::Typed,
            line: TypedLine::Opens,
        }
    }

    fn try_inline(&self, input: &Input) -> Inline {
        self.0.fetch_add(input.body.len() as u64, Ordering::Relaxed);
        Inline::Wrote
    }

    fn arm_lane(&self) -> Option<LaneGuard> {
        None
    }

    fn encoder(&self) -> Result<Box<dyn InputEncoder>, InputError> {
        Err(InputError::TooLarge)
    }

    fn credits(&self) -> Credits {
        Credits::new(0)
    }

    fn submit(&self, request: Encoded) -> Result<(), NotQueued> {
        Err(NotQueued::Closed(request))
    }
}

/// The test harness has a thread of its own, so the fewest over many tries is
/// what the key itself took.
fn fewest_allocations(mut work: impl FnMut()) -> u64 {
    alloc::enable();
    let tries = (0..200).map(|_| {
        let before = alloc::stats().unwrap();
        for _ in 0..10 {
            work();
        }
        alloc::stats().unwrap().delta(&before).allocs
    });
    tries.min().unwrap()
}

#[test]
fn a_plain_key_allocates_nothing_in_the_contract() {
    let wrote = Arc::new(AtomicU64::new(0));
    let fast = FastPort::new(Nothing(wrote.clone()));
    let format: Tag = "key/1".parse().unwrap();
    // What a frame leaves in memory: a key is a slice of it.
    let frame = bytes::Bytes::from(b"abc".to_vec());
    let allocated = fewest_allocations(|| {
        let input = Input {
            format: format.clone(),
            body: Body(frame.slice(1..2)),
            act: InputAct::Typed,
            operation: None,
            quiet_ms: None,
        };
        let class = fast.classify(&input);
        assert_eq!(class.line, TypedLine::Opens);
        assert_eq!(fast.try_inline(&input), Inline::Wrote);
    });
    assert_eq!(allocated, 0);
    assert!(wrote.load(Ordering::Relaxed) >= 2000);
    // The count is real: a boxed name, as the plan had it, is seen.
    let boxed = fewest_allocations(|| {
        let name: Box<str> = format.as_str().into();
        std::hint::black_box(name);
    });
    assert_eq!(boxed, 10);
}

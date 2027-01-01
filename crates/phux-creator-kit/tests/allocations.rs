//! What the contract itself allocates for a plain key: nothing.
//!
//! Alone in its binary, because the count is of the whole process.

#![allow(clippy::unwrap_used, reason = "integration tests")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use phux_perf::alloc::{self, Counting};
use phux_protocol::input::key::{KeyAction, PhysicalKey};
use phux_protocol::wire::decode::Decoder;
use phux_protocol::wire::encode::Encoder;
use phux_resource::creator::{
    Body, Credits, Encoded, FastInput, FastPort, Inline, Input, InputAct, InputClass, InputEncoder,
    InputError, InputVerdict, LaneGuard, NotQueued, Tag, TypedLine,
};

#[global_allocator]
static ALLOC: Counting = Counting::system();

/// A key as today's protocol writes one, read in place: the text is a slice
/// of the frame it came in.
struct KeyRef<'a> {
    action: u32,
    key: u32,
    mods: u16,
    composing: bool,
    text: Option<&'a str>,
}

impl<'a> KeyRef<'a> {
    fn read(body: &'a [u8]) -> Option<Self> {
        let mut dec = Decoder::new(body);
        let action = dec.read_u32_be().ok()?;
        let key = dec.read_u32_be().ok()?;
        let mods = dec.read_u16_be().ok()? | dec.read_u16_be().ok()?;
        let composing = dec.read_u8().ok()? != 0;
        let text = match dec.read_u8().ok()? {
            0 => None,
            _ => Some(dec.read_str().ok()?),
        };
        Some(Self {
            action,
            key,
            mods,
            composing,
            text,
        })
    }

    /// What goes straight in, by today's rule for an ordinary shell.
    fn plain(&self) -> Option<&'a str> {
        let pressed = self.action != KeyAction::Release as u32;
        let text = self.text.filter(|text| !text.is_empty())?;
        let ordinary = text.bytes().all(|byte| byte >= 0x20 && byte != 0x7f);
        (pressed && !self.composing && self.mods == 0 && ordinary).then_some(text)
    }

    const fn line(&self) -> TypedLine {
        if self.key == PhysicalKey::Enter as u32 {
            TypedLine::Closes
        } else {
            TypedLine::Opens
        }
    }
}

/// `key` with `text`, as a client sends it.
fn frame(key: PhysicalKey, text: Option<&str>) -> bytes::Bytes {
    let mut out = bytes::BytesMut::new();
    let mut enc = Encoder::new(&mut out);
    enc.write_u32_be(KeyAction::Press as u32);
    enc.write_u32_be(key as u32);
    enc.write_u16_be(0);
    enc.write_u16_be(0);
    enc.write_u8(0);
    enc.write_u8(u8::from(text.is_some()));
    if let Some(text) = text {
        enc.write_str(text);
    }
    enc.write_u8(0);
    out.freeze()
}

/// Reads real keys and writes them to a pipe nobody reads: a number.
#[derive(Debug, Default)]
struct Keys(Arc<AtomicU64>);

impl FastInput for Keys {
    fn classify(&self, input: &Input) -> InputClass {
        let line = KeyRef::read(&input.body).map_or(TypedLine::Keeps, |key| key.line());
        InputClass {
            act: InputAct::Typed,
            line,
        }
    }

    fn try_inline(&self, input: &Input) -> (InputClass, Inline) {
        let Some(key) = KeyRef::read(&input.body) else {
            let why = "not a key".to_owned();
            return (
                self.classify(input),
                Inline::Handled(InputVerdict::Refused { why }),
            );
        };
        let class = InputClass {
            act: InputAct::Typed,
            line: key.line(),
        };
        let Some(text) = key.plain() else {
            return (class, Inline::Busy);
        };
        self.0.fetch_add(text.len() as u64, Ordering::Relaxed);
        (class, Inline::Wrote)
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

/// From the bytes of a frame to the write, with what it did to the line.
#[test]
fn a_plain_key_is_read_said_and_written_without_an_allocation() {
    let wrote = Arc::new(AtomicU64::new(0));
    let fast = FastPort::new(Keys(wrote.clone()));
    let format: Tag = "phux.key/1".parse().unwrap();
    let input = |body: &bytes::Bytes| Input {
        format: format.clone(),
        body: Body(body.clone()),
        act: InputAct::Typed,
        operation: None,
        quiet_ms: None,
        for_reader: None,
    };
    let letter = frame(PhysicalKey::A, Some("é"));
    let allocated = fewest_allocations(|| {
        let (class, did) = fast.try_inline(&input(&letter));
        assert_eq!((class.line, did), (TypedLine::Opens, Inline::Wrote));
    });
    assert_eq!(allocated, 0);
    assert!(wrote.load(Ordering::Relaxed) >= 4000);
    let enter = frame(PhysicalKey::Enter, None);
    let (class, did) = fast.try_inline(&input(&enter));
    assert_eq!((class.line, did), (TypedLine::Closes, Inline::Busy));
    // The count is real. Copying the text, as a decoder that owns its key
    // does, is seen every time.
    let copied = fewest_allocations(|| {
        let key = KeyRef::read(&letter).unwrap();
        std::hint::black_box(key.text.map(str::to_owned));
    });
    assert_eq!(copied, 10);
}

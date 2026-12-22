//! What is sent per key and per chunk allocates nothing, either way.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::{Input, Resize, ViewUp};
use phux_protocol::v2::creator::{BlockInput, BlockResize, SnapshotOutput, StreamOutput};
use phux_protocol::v2::relay::{Numbers, Passing};
use phux_protocol::v2::server::{CutChunk, LogRecord, Output, Snapshot, ViewDown};
use phux_protocol::v2::{
    Act, BlockKey, CreatorGeneration, Data, FromClient, FromCreator, FromServer, Open, RunId, Size,
    SizeUnit, Stamp, ToClient, ToCreator, ToServer,
};
use phux_protocol::wire::framing::split_frame;

std::thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

struct Probe;

fn note() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = COUNT.try_with(|n| n.set(n.get() + 1));
    }
}

// SAFETY: forwards every call to `System` unchanged; the only addition is
// bumping a thread-local `Cell`, which never touches the returned memory.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller upholds `alloc`'s layout contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: the caller upholds `realloc`'s pointer/layout contract.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds `dealloc`'s pointer/layout pairing.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static PROBE: Probe = Probe;

fn allocations(body: impl FnOnce()) -> usize {
    COUNT.set(0);
    COUNTING.set(true);
    body();
    COUNTING.set(false);
    COUNT.get()
}

const SIZE: Size = Size {
    width: 80,
    height: 24,
    unit: Open::Known(SizeUnit::Cells),
    cell: Some((8, 16)),
};

/// Every message sent per key or per chunk, and whether a server reads it.
fn hot() -> Vec<(bool, Bytes, Encode)> {
    let stream = StreamId::new(3).unwrap();
    let bytes = Data(vec![b'x'; 4096].into());
    let (generation, block, run) = (
        CreatorGeneration(1),
        BlockKey::from_bytes([1; 16]),
        RunId(1),
    );
    let up: [FromClient; 3] = [
        Input {
            stream,
            seq: 1,
            act: Act::Typed,
            format: 0,
            bytes: bytes.clone(),
        }
        .into(),
        Resize { stream, size: SIZE }.into(),
        ViewUp {
            stream,
            bytes: bytes.clone(),
        }
        .into(),
    ];
    let from: [FromCreator; 2] = [
        StreamOutput {
            generation,
            block,
            run,
            output: "screen".into(),
            seq: 1,
            bytes: bytes.clone(),
        }
        .into(),
        SnapshotOutput {
            generation,
            block,
            run,
            output: "tree".into(),
            format: "acme.a/1".into(),
            size: Some(SIZE),
            body: bytes.clone(),
        }
        .into(),
    ];
    let to: [ToCreator; 2] = [
        BlockInput {
            generation,
            block,
            run,
            act: Act::Typed,
            format: "acme.stroke/1".into(),
            bytes: bytes.clone(),
            operation: None,
            quiet_ms: None,
        }
        .into(),
        BlockResize {
            generation,
            block,
            run,
            size: SIZE,
        }
        .into(),
    ];
    let mut all = Vec::new();
    for message in up {
        all.push(row(true, move |out| message.encode(out).unwrap()));
    }
    for message in from {
        all.push(row(true, move |out| message.encode(out).unwrap()));
    }
    for message in to {
        all.push(row(false, move |out| message.encode(out).unwrap()));
    }
    for message in down(stream, &bytes) {
        all.push(row(false, move |out| message.encode(out).unwrap()));
    }
    all
}

fn down(stream: StreamId, bytes: &Data) -> [ToClient; 5] {
    let bytes = || bytes.clone();
    [
        Output {
            stream,
            cut: 1,
            seq: 1,
            bytes: bytes(),
        }
        .into(),
        CutChunk {
            stream,
            cut: 1,
            index: 0,
            bytes: bytes(),
        }
        .into(),
        LogRecord {
            stream,
            run: RunId(1),
            seq: 1,
            at: Stamp(1),
            kind: "said".into(),
            withheld: None,
            source_seq: Some(1),
            by: None,
            body: bytes(),
        }
        .into(),
        Snapshot {
            stream,
            version: 1,
            size: Some(SIZE),
            format: "acme.a/1".into(),
            body: bytes(),
        }
        .into(),
        ViewDown {
            stream,
            bytes: bytes(),
        }
        .into(),
    ]
}

type Encode = Box<dyn Fn(&mut BytesMut)>;

fn row(up: bool, encode: impl Fn(&mut BytesMut) + 'static) -> (bool, Bytes, Encode) {
    let mut out = BytesMut::new();
    encode(&mut out);
    // As a connection gets it: split off a buffer that goes on.
    encode(&mut out);
    let frame = split_frame(&mut out).unwrap().unwrap();
    (up, frame.freeze(), Box::new(encode))
}

#[test]
fn hot_messages_encode_into_a_reused_buffer_without_allocating() {
    let mut out = BytesMut::with_capacity(64 * 1024);
    for (_, frame, encode) in hot() {
        let count = allocations(|| {
            for _ in 0..64 {
                out.clear();
                encode(&mut out);
            }
        });
        assert_eq!(count, 0, "type {:#04x}", frame[4]);
    }
}

#[test]
fn hot_messages_decode_without_allocating_or_copying() {
    for (up, frame, _) in hot() {
        let inside = frame.as_ptr_range();
        let count = allocations(|| {
            let body = if up {
                let read = ToServer::decode(&frame).unwrap();
                body_of(&read)
            } else {
                body_of(&FromServer::decode(&frame).unwrap())
            };
            if let Some(at) = body {
                assert!(inside.contains(&at));
            }
        });
        assert_eq!(count, 0, "type {:#04x}", frame[4]);
    }
}

/// Where the bytes a message carries are.
trait Carries {
    fn body(&self) -> Option<&Data>;
}

impl Carries for ToServer {
    fn body(&self) -> Option<&Data> {
        match self {
            Self::Client(FromClient::Input(m)) => Some(&m.bytes),
            Self::Client(FromClient::ViewUp(m)) => Some(&m.bytes),
            Self::Creator(FromCreator::StreamOutput(m)) => Some(&m.bytes),
            Self::Creator(FromCreator::SnapshotOutput(m)) => Some(&m.body),
            _ => None,
        }
    }
}

impl Carries for FromServer {
    fn body(&self) -> Option<&Data> {
        match self {
            Self::Client(ToClient::Output(m)) => Some(&m.bytes),
            Self::Client(ToClient::CutChunk(m)) => Some(&m.bytes),
            Self::Client(ToClient::LogRecord(m)) => Some(&m.body),
            Self::Client(ToClient::Snapshot(m)) => Some(&m.body),
            Self::Client(ToClient::ViewDown(m)) => Some(&m.bytes),
            Self::Creator(ToCreator::BlockInput(m)) => Some(&m.bytes),
            _ => None,
        }
    }
}

fn body_of(message: &impl Carries) -> Option<*const u8> {
    message.body().map(|data| data.0.as_ptr())
}

/// What a hub does to each: read it whole, and write it again under the
/// view's number on the next connection.
#[test]
fn a_hub_passes_hot_messages_on_without_allocating() {
    let next = Numbers {
        request_id: None,
        stream: StreamId::new(9),
    };
    let mut out = BytesMut::with_capacity(64 * 1024);
    let mut passed = 0;
    for (up, frame, _) in hot() {
        let take = |frame: &Bytes| {
            if up {
                Passing::from_client(frame)
            } else {
                Passing::from_server(frame)
            }
        };
        if take(&frame).is_err() {
            continue;
        }
        let count = allocations(|| {
            for _ in 0..64 {
                out.clear();
                take(&frame).unwrap().pass(next, None, &mut out).unwrap();
            }
        });
        assert_eq!(count, 0, "type {:#04x}", frame[4]);
        let there = take(&out.split().freeze()).unwrap();
        assert_eq!(there.numbers(), next);
        out.reserve(64 * 1024);
        passed += 1;
    }
    // Every one but the four between a creator and its own server.
    assert_eq!(passed, 8);
}

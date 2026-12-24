//! What one key costs, counted exactly: locks, allocations and handoffs
//! between threads. Every number is the server's own code over a PTY that
//! swallows bytes (`key_path`, `typing_fixture`).
//!
//! A number that falls is good news: put the new one here. One that rises
//! made typing slower for everybody, and needs a reason in the commit.
//!
//! One test in its own binary: the allocator below counts every thread.
#![cfg(feature = "testing")]
#![allow(clippy::unwrap_used, reason = "test assertions")]

use bytes::Bytes;
use phux_perf::alloc;
use phux_protocol::input::key::KeyEvent;
use phux_server::SharedState;
use phux_server::runtime::connections::key_path::KeyPath;
use phux_terminal::actor::fast_pty;
use phux_terminal::actor::typing_fixture::{self as typing, TypingPane};

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting::system();

/// Keys a count is taken over. A channel makes room for 32 messages at a
/// time, so a multiple of that; a cost not paid by every key still shows.
const KEYS: u64 = 64;

/// Batches of [`KEYS`] that are counted; the one with the fewest allocations
/// is taken. The allocator counts every thread of the process, the test
/// harness too, and what those add is no cost of a key. A cost of a key is in
/// every batch.
const BATCHES: usize = 5;

/// What one key took.
#[derive(Debug, PartialEq, Eq)]
struct PerKey {
    /// The server's one state lock, taken by any thread.
    state_locks: u64,
    /// The pane's writer locks.
    writer_locks: u64,
    /// Queues crossed, each a handoff to another thread.
    handoffs: u64,
    /// Heap allocations.
    allocations: u64,
}

/// `total` divided among [`KEYS`] keys, which all cost the same.
fn each(total: u64) -> u64 {
    assert_eq!(total % KEYS, 0, "{total} over {KEYS} keys");
    total / KEYS
}

fn allocations() -> u64 {
    alloc::stats().unwrap().allocs
}

struct Typing {
    pane: TypingPane,
    server: KeyPath,
}

impl Typing {
    fn new() -> Self {
        let pane = TypingPane::new().unwrap();
        let server = KeyPath::new(pane.handle(), pane.token()).unwrap();
        Self { pane, server }
    }

    /// Send `event` all the way to the PTY. Returns the handoffs it took.
    fn press(&mut self, framed: &bytes::BytesMut) -> usize {
        self.server.receive(framed);
        self.server.run_lane() + self.pane.run_actor() + self.pane.run_writer()
    }

    fn measure(&mut self, event: KeyEvent) -> PerKey {
        let framed = self.server.frame(event);
        // The first keys attach the encoder and name the pane's controller.
        for _ in 0..KEYS {
            self.press(&framed);
        }
        let quietest = (0..BATCHES)
            .map(|_| self.batch(&framed))
            .min_by_key(|took| took.allocations)
            .unwrap();
        PerKey {
            state_locks: each(quietest.state_locks),
            writer_locks: each(quietest.writer_locks),
            handoffs: each(quietest.handoffs),
            allocations: each(quietest.allocations),
        }
    }

    /// What [`KEYS`] keys took together.
    fn batch(&mut self, framed: &bytes::BytesMut) -> PerKey {
        let written = self.pane.written();
        let locks = (SharedState::locks_taken(), fast_pty::locks_taken());
        let allocs = allocations();
        let handoffs: usize = (0..KEYS).map(|_| self.press(framed)).sum();
        let allocs = allocations() - allocs;
        let took = PerKey {
            state_locks: SharedState::locks_taken() - locks.0,
            writer_locks: fast_pty::locks_taken() - locks.1,
            handoffs: handoffs as u64,
            allocations: allocs,
        };
        assert_eq!(self.pane.written() - written, KEYS, "each key is one byte");
        took
    }

    /// Allocations and state locks for one chunk of output, from the actor
    /// to the bytes for the socket.
    fn measure_output(&mut self) -> (u64, u64) {
        let chunk = Bytes::from_static(b"a");
        let mut forward = || {
            self.pane.output(chunk.clone());
            assert!(self.server.forward_output() > chunk.len(), "forwarded");
        };
        // Once round the broadcast ring: macOS allocates each slot's mutex
        // when it is first locked.
        let ring = phux_server::resource::output_broadcast_capacity() as u64;
        (0..ring.max(KEYS)).for_each(|_| forward());
        let mut batch = || {
            let before = (allocations(), SharedState::locks_taken());
            (0..KEYS).for_each(|_| forward());
            let after = (allocations(), SharedState::locks_taken());
            (after.0 - before.0, after.1 - before.1)
        };
        let (allocs, locks) = (0..BATCHES).map(|_| batch()).min().unwrap();
        (each(allocs), each(locks))
    }
}

/// Plain text in an ordinary shell is written where it was read. Everything
/// else is queued: the input lane, the pane's actor, then its writer. The two
/// are asserted apart because an average would hide a slowdown in either.
#[test]
fn each_key_costs_what_it_did() {
    alloc::enable();
    let queued = |allocations| PerKey {
        state_locks: 6,
        writer_locks: 5,
        handoffs: 3,
        allocations,
    };

    let mut shell = Typing::new();
    let letter = PerKey {
        state_locks: 3,
        writer_locks: 3,
        handoffs: 0,
        allocations: 1,
    };
    assert_eq!(shell.measure(typing::letter()), letter);
    assert_eq!(shell.measure(typing::enter()), queued(2));
    assert_eq!(shell.measure(typing::ctrl_w()), queued(2));

    // The same letter, in a program that turned on the Kitty protocol.
    let mut kitty = Typing::new();
    kitty.pane.output(Bytes::from_static(typing::KITTY_KEYS_ON));
    assert_eq!(kitty.measure(typing::letter()), queued(4));

    // The way back: a chunk alone is not copied, and takes no lock.
    assert_eq!(shell.measure_output(), (0, 0));
}

//! A read of the screen allocates for its rows, not for every cell of them.
//! In a binary of its own, as it counts what the whole program allocates.

#![allow(clippy::expect_used, reason = "tests")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use libghostty_vt::Terminal as GhosttyTerminal;
use phux_terminal::grid::SnapshotSynthesizer;

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: delegates every operation to the system allocator unchanged; the
// only addition is a relaxed counter bump on alloc.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: forwarded unchanged; the caller upholds `alloc`'s contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged; `ptr` came from `System` via `alloc`,
        // and the caller upholds `dealloc`'s contract.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const COLS: u16 = 80;
const ROWS: u16 = 40;

#[test]
fn screen_projection_allocates_per_row_not_per_glyph() {
    let mut terminal = GhosttyTerminal::new(COLS, ROWS).expect("terminal");
    let line = "a界e\u{301} ".repeat(15);
    terminal.vt_write(
        vec![line.as_str(); usize::from(ROWS)]
            .join("\r\n")
            .as_bytes(),
    );
    let mut synth = SnapshotSynthesizer::new().expect("synth");
    synth.screen_state(&terminal, 1).expect("warm up");
    let before = ALLOCS.load(Ordering::Relaxed);
    let screen = synth.screen_state(&terminal, 1).expect("screen");
    let allocs = ALLOCS.load(Ordering::Relaxed) - before;
    assert_eq!(screen.lines, vec![line.trim_end(); usize::from(ROWS)]);
    // Allow row buffers, owned lines and scratch, not a Vec for every cell.
    assert!(
        allocs <= 4 * usize::from(ROWS),
        "{allocs} allocations for {ROWS} rows"
    );
}

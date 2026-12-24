//! Terminal restore sequences for signal handler context.
//!
//! MODIFIED FROM UPSTREAM (`xai-crash-handler`): the unused mouse-only
//! constants and Windows writer were removed. See the Cargo.toml header.

// `RESTORE_SEQ` is deliberately a superset of the modes phux enables (it also
// resets ?1000 and ?1015). Resetting a mode that was never set is a no-op,
// while missing one leaves a wedged terminal the user has to `reset` by hand.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Full escape sequence to restore the terminal to a sane state.
///
/// The kitty CSI-u pop precedes `?1049l` per spec (the protocol stack
/// is per-screen).
pub const RESTORE_SEQ: &[u8] =
    b"\x1b[?2026l\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1015l\x1b[?1006l\x1b[?2004l\x1b[?1004l\x1b[?2031l\x1b]112\x07\x1b[0 q\x1b[<u\x1b[?1049l";

/// Where a crash writes [`RESTORE_SEQ`].
#[cfg(unix)]
static TERMINAL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(2);

/// The shape that [`RESTORE_SEQ`] gives the cursor, 0 for the terminal's own.
static CURSOR_SHAPE: AtomicU8 = AtomicU8::new(0);

/// Whether the terminal has put a window title by that it must get back.
static TITLE_OWED: AtomicBool = AtomicBool::new(false);

/// XTWINOPS: the window title back from the terminal's title stack.
pub const POP_TITLE: &[u8] = b"\x1b[23;2t";

/// Where the digit of `CSI 0 SP q` is in [`RESTORE_SEQ`].
const SHAPE_AT: usize = {
    let mut at = 0;
    while !matches!(
        (RESTORE_SEQ[at], RESTORE_SEQ[at + 1], RESTORE_SEQ[at + 2]),
        (b'0', b' ', b'q')
    ) {
        at += 1;
    }
    at
};

/// Remember the shape the cursor had (a DECSCUSR number, 0 to 6).
pub fn set_cursor_shape(shape: u8) {
    if shape <= 6 {
        CURSOR_SHAPE.store(shape, Ordering::Release);
    }
}

/// The shape the cursor had, or 0 when the terminal did not say.
pub fn cursor_shape() -> u8 {
    CURSOR_SHAPE.load(Ordering::Acquire)
}

/// Say whether a crash has to write [`POP_TITLE`].
pub fn set_title_owed(owed: bool) {
    TITLE_OWED.store(owed, Ordering::Release);
}

/// What a crash writes: [`RESTORE_SEQ`] with the cursor's own shape, and the
/// title. Answers how much of the buffer it is. Allocates nothing.
fn restore_bytes(shape: u8, title: bool) -> ([u8; RESTORE_SEQ.len() + POP_TITLE.len()], usize) {
    let mut bytes = [0; RESTORE_SEQ.len() + POP_TITLE.len()];
    let (seq, pop) = bytes.split_at_mut(RESTORE_SEQ.len());
    seq.copy_from_slice(RESTORE_SEQ);
    seq[SHAPE_AT] = b'0' + shape;
    pop.copy_from_slice(POP_TITLE);
    let len = if title {
        bytes.len()
    } else {
        RESTORE_SEQ.len()
    };
    (bytes, len)
}

/// Look up which output is the terminal: stdout, where the frames go, unless
/// it is something else. Stderr may be a log file.
#[cfg(unix)]
pub(crate) fn find_terminal() {
    // SAFETY: `isatty` only looks at the descriptor.
    let fd = if unsafe { libc::isatty(1) } == 1 {
        1
    } else {
        2
    };
    TERMINAL.store(fd, std::sync::atomic::Ordering::Release);
}

/// Write terminal restore sequences to the terminal using raw `libc::write`.
///
/// This is async-signal-safe: atomic loads, a copy and one `write(2)`.
#[cfg(unix)]
pub(crate) fn restore_in_signal_handler() {
    let (bytes, len) = restore_bytes(cursor_shape(), TITLE_OWED.load(Ordering::Acquire));
    write_to_terminal(&bytes[..len]);
}

/// The same before the first paint: the cursor still has its own shape, and
/// the terminal may not have said which.
#[cfg(unix)]
pub(crate) fn restore_unpainted_in_signal_handler() {
    write_to_terminal(&RESTORE_SEQ[..SHAPE_AT - 2]);
    write_to_terminal(&RESTORE_SEQ[SHAPE_AT + 3..]);
}

#[cfg(unix)]
fn write_to_terminal(bytes: &[u8]) {
    let terminal = TERMINAL.load(Ordering::Acquire);
    // SAFETY: `write(2)` is async-signal-safe and reads exactly `bytes`. A
    // short or failed write is ignored: there is nothing useful to do about it
    // while dying.
    unsafe {
        libc::write(terminal, bytes.as_ptr().cast::<libc::c_void>(), bytes.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position_of(needle: &[u8]) -> usize {
        RESTORE_SEQ
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| {
                panic!(
                    "RESTORE_SEQ must contain {:?}",
                    std::str::from_utf8(needle).unwrap_or("<binary>")
                )
            })
    }

    #[test]
    fn restore_seq_pops_kitty_before_alt_screen_leave() {
        assert!(position_of(b"\x1b[<u") < position_of(b"\x1b[?1049l"));
    }

    #[test]
    fn restore_seq_gives_the_cursor_its_own_look_back() {
        position_of(b"\x1b[0 q");
        position_of(b"\x1b]112\x07");
    }

    #[test]
    fn a_crash_restores_the_shape_and_title_there_were() {
        let (bytes, len) = restore_bytes(0, false);
        assert_eq!(&bytes[..len], RESTORE_SEQ);
        let (bytes, len) = restore_bytes(4, true);
        let text = String::from_utf8_lossy(&bytes[..len]);
        assert!(text.contains("\x1b[4 q\x1b[<u\x1b[?1049l"), "{text:?}");
        assert!(text.ends_with("\x1b[23;2t"), "{text:?}");
    }

    #[test]
    fn restore_seq_ends_synchronized_update_first() {
        // Multiplexers (zellij/tmux) must stop buffering before subsequent
        // resets arrive, otherwise they get batched onto the wrong screen.
        let end_sync = b"\x1b[?2026l";
        assert_eq!(&RESTORE_SEQ[..end_sync.len()], end_sync);
    }
}

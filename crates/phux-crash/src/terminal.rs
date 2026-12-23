//! Terminal restore sequences for signal handler context.
//!
//! MODIFIED FROM UPSTREAM (`xai-crash-handler`): the unused mouse-only
//! constants and Windows writer were removed. See the Cargo.toml header.

// `RESTORE_SEQ` is deliberately a superset of the modes phux enables (it also
// resets ?1000 and ?1015). Resetting a mode that was never set is a no-op,
// while missing one leaves a wedged terminal the user has to `reset` by hand.

/// Full escape sequence to restore the terminal to a sane state.
///
/// The kitty CSI-u pop precedes `?1049l` per spec (the protocol stack
/// is per-screen).
pub const RESTORE_SEQ: &[u8] =
    b"\x1b[?2026l\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1015l\x1b[?1006l\x1b[?2004l\x1b[?1004l\x1b[?2031l\x1b[0 q\x1b[<u\x1b[?1049l";

/// Write terminal restore sequences to stderr using raw `libc::write`.
///
/// This is async-signal-safe: it only calls `write(2)` on fd 2 (stderr).
#[cfg(unix)]
pub(crate) fn restore_in_signal_handler() {
    // SAFETY: `write(2)` is async-signal-safe and reads exactly
    // `RESTORE_SEQ.len()` bytes from a `'static` slice. A short or failed
    // write is ignored: there is nothing useful to do about it while dying.
    unsafe {
        libc::write(
            2, // stderr
            RESTORE_SEQ.as_ptr().cast::<libc::c_void>(),
            RESTORE_SEQ.len(),
        );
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
    fn restore_seq_gives_the_cursor_its_own_shape_back() {
        position_of(b"\x1b[0 q");
    }

    #[test]
    fn restore_seq_ends_synchronized_update_first() {
        // Multiplexers (zellij/tmux) must stop buffering before subsequent
        // resets arrive, otherwise they get batched onto the wrong screen.
        let end_sync = b"\x1b[?2026l";
        assert_eq!(&RESTORE_SEQ[..end_sync.len()], end_sync);
    }
}

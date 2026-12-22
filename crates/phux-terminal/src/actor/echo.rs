//! `echo.inline`: from a key the receive task wrote itself to the pane's
//! next output.
//!
//! `echo.server` starts when the actor queues a write, so it never sees a
//! key that skipped the actor. This clock sits beside the inline writer. It
//! costs that path no clock read: the write is already timed.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::perf::ECHO_QUIET_WINDOW;

/// Times are nanoseconds since `base`, never zero; zero is "none". The
/// receive task and the actor share the runtime's one thread, so relaxed
/// words are enough and a lost sample is all a race could cost.
#[derive(Debug)]
pub(super) struct EchoClock {
    base: Instant,
    last_output: AtomicU64,
    armed: AtomicU64,
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

impl EchoClock {
    pub(super) fn new() -> Self {
        Self {
            base: Instant::now(),
            last_output: AtomicU64::new(0),
            armed: AtomicU64::new(0),
        }
    }

    fn since_base(&self, at: Instant) -> u64 {
        nanos(at.saturating_duration_since(self.base)).max(1)
    }

    /// A key is about to be written, at `at`. Counted only after
    /// [`ECHO_QUIET_WINDOW`] without output, as `echo.server` does: output
    /// already on its way would pass for the echo.
    pub(super) fn arm(&self, at: Instant) {
        let now = self.since_base(at);
        let last = self.last_output.load(Relaxed);
        if last == 0 || now.saturating_sub(last) >= nanos(ECHO_QUIET_WINDOW) {
            self.armed.store(now, Relaxed);
        }
    }

    /// The write failed, so no output answers it.
    pub(super) fn disarm(&self) {
        self.armed.store(0, Relaxed);
    }

    /// The pane printed, seen at `at`: how long after the armed key.
    pub(super) fn output(&self, at: Instant) -> Option<Duration> {
        let now = self.since_base(at);
        self.last_output.store(now, Relaxed);
        if self.armed.load(Relaxed) == 0 {
            return None;
        }
        let armed = self.armed.swap(0, Relaxed);
        Some(Duration::from_nanos(now.saturating_sub(armed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_sampled_once_and_only_after_quiet() {
        let clock = EchoClock::new();
        let at = |ms| clock.base + Duration::from_millis(ms);
        assert_eq!(clock.output(at(1)), None, "output nobody asked for");
        clock.arm(at(50));
        assert_eq!(clock.output(at(60)), None, "the pane was still printing");
        clock.arm(at(160));
        assert_eq!(clock.output(at(163)), Some(Duration::from_millis(3)));
        assert_eq!(clock.output(at(164)), None, "one sample a key");
        clock.arm(at(400));
        clock.disarm();
        assert_eq!(clock.output(at(401)), None, "a failed write has no echo");
    }
}

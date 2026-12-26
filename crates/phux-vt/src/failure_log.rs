//! What the engine says about its own failures, in the host's log.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use libghostty_vt::sys::{LOGGER, Level, Logger};

/// A pane can fail its engine with every write, so only so many lines go out in a while.
const LINES: u32 = 5;
const WHILE: Duration = Duration::from_secs(10);

/// The lines since `from`.
struct Budget {
    from: Instant,
    lines: u32,
}

impl Budget {
    /// How many lines were left out before this one, or `None` to leave it out too.
    fn spend(&mut self, now: Instant) -> Option<u32> {
        let mut left_out = 0;
        if now.saturating_duration_since(self.from) >= WHILE {
            left_out = self.lines.saturating_sub(LINES);
            (self.from, self.lines) = (now, 0);
        }
        self.lines = self.lines.saturating_add(1);
        (self.lines <= LINES).then_some(left_out)
    }
}

struct FailureLog(Mutex<Option<Budget>>);

impl Logger for FailureLog {
    fn log(&self, level: Level, _scope: &str, message: &str) {
        if level != Level::Error {
            return;
        }
        // The engine calls this from C, where a panic would end the process.
        let Ok(mut budget) = self.0.lock() else {
            return;
        };
        let now = Instant::now();
        let budget = budget.get_or_insert(Budget {
            from: now,
            lines: 0,
        });
        if let Some(left_out) = budget.spend(now) {
            tracing::error!(left_out, "terminal engine: {message}");
        }
    }
}

/// Send what the engine says about its own failures to `tracing`. Call this
/// before the first terminal is made: the engine takes no logger later.
pub fn log_failures() {
    static LOG: FailureLog = FailureLog(Mutex::new(None));
    if let Err(error) = LOGGER.install(&LOG) {
        tracing::warn!(%error, "the terminal engine's failures are not logged");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_is_cut_and_the_next_line_counts_what_was_left_out() {
        let from = Instant::now();
        let mut budget = Budget { from, lines: 0 };
        let sent = (0..100).filter(|_| budget.spend(from).is_some()).count();
        assert_eq!(sent, 5);
        assert_eq!(budget.spend(from + WHILE), Some(95));
        assert_eq!(budget.spend(from + WHILE), Some(0));
    }
}

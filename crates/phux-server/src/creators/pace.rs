//! How often one creator may make the server write, all its connections
//! together.

use phux_core::Stamp;

/// Writes one creator may cause each second, over time. A write is one
/// commit, however many records are in it.
///
/// This and [`BURST`] are estimates, not measured. Whoever goes over them is
/// named in the server's log ("has to wait"), once a minute at most.
pub const WRITES_PER_SECOND: u64 = 250;

/// Writes it may cause at once after it was quiet: enough to come back with
/// a thousand things. An estimate, as [`WRITES_PER_SECOND`] is.
pub const BURST: u64 = 1_000;

const EACH_MS: u64 = 1_000 / WRITES_PER_SECOND;

/// Longest anyone waits, however much it wrote with one message.
const LONGEST_MS: u64 = 10_000;

/// How often the log says that one has to wait.
const SAID_EVERY_MS: u64 = 60_000;

/// One creator's pace: when all it has written would have been due, and
/// when the log last said that it has to wait.
#[derive(Debug, Default)]
pub(super) struct Pace(u64, Option<Stamp>);

impl Pace {
    /// It made the server write this often.
    pub(super) fn wrote(&mut self, times: u64, now: Stamp) {
        let now = now.as_millis();
        let earliest = now.saturating_sub(BURST * EACH_MS);
        let due = if self.0 > now + LONGEST_MS {
            earliest
        } else {
            self.0.max(earliest)
        };
        self.0 = due + (times * EACH_MS).min(LONGEST_MS);
    }

    /// Whether it has to wait and the log does not say so yet.
    pub(super) fn is_news(&mut self, now: Stamp) -> bool {
        let said = self.1.filter(|at| *at <= now);
        let is_said = said.is_some_and(|at| now.as_millis() - at.as_millis() < SAID_EVERY_MS);
        let is_news = !is_said && self.rests_until(now).is_some();
        if is_news {
            self.1 = Some(now);
        }
        is_news
    }

    /// Whether it wrote so little lately that nothing needs to be remembered.
    pub(super) const fn is_quiet(&self, now: Stamp) -> bool {
        let now = now.as_millis();
        self.0 <= now.saturating_sub(BURST * EACH_MS) || self.0 > now + LONGEST_MS
    }

    /// When it may write again, if not now.
    pub(super) fn rests_until(&self, now: Stamp) -> Option<Stamp> {
        let wait = self.0.saturating_sub(now.as_millis());
        // Nobody ever has to wait that long: the clock was set back.
        (1..=LONGEST_MS).contains(&wait).then_some(Stamp(self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: u64 = 1_800_000_000_000;

    #[test]
    fn a_burst_is_free_and_then_it_waits_its_turn() {
        let mut pace = Pace::default();
        let now = Stamp(NOON);
        for n in 0..BURST {
            assert_eq!(pace.rests_until(now), None, "{n}");
            pace.wrote(1, now);
        }
        // All of it was due until now, and one more is over.
        assert_eq!(pace.rests_until(now), None);
        pace.wrote(1, now);
        let next = Stamp(NOON + EACH_MS);
        assert_eq!(pace.rests_until(now), Some(next));
        assert_eq!(pace.rests_until(next), None);
        assert!(!pace.is_quiet(Stamp(NOON + BURST * EACH_MS)));
        assert!(pace.is_quiet(Stamp(NOON + (BURST + 1) * EACH_MS)));
        // The log says it once a minute, however often it happens.
        assert!(pace.is_news(now));
        pace.wrote(5, next);
        assert!(!pace.is_news(next));
        let later = Stamp(NOON + SAID_EVERY_MS);
        assert!(!pace.is_news(later), "it does not wait any more");
        pace.wrote(BURST + 1, later);
        assert!(pace.is_news(later));
    }

    #[test]
    fn a_clock_that_was_set_back_stops_nobody() {
        let mut pace = Pace::default();
        pace.wrote(BURST + 1, Stamp(NOON));
        let before = Stamp(NOON - 3_600_000);
        assert_eq!(pace.rests_until(before), None);
        assert!(pace.is_quiet(before));
        // And from there it counts as ever.
        pace.wrote(1, before);
        assert_eq!(pace.rests_until(before), None);
        pace.wrote(BURST, before);
        assert_eq!(
            pace.rests_until(before),
            Some(Stamp(before.as_millis() + EACH_MS))
        );
    }
}

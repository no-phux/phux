//! Per-credential write rate. Bytes accepted inside the window count, and
//! a write that would pass the cap is `too_large`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct Rates {
    events: Mutex<HashMap<String, Vec<(Instant, u64)>>>,
}

impl Rates {
    fn admit(&self, key: &str, now: Instant, bytes: u64, limit: u64, window: Duration) -> bool {
        let Ok(mut events) = self.events.lock() else {
            return false;
        };
        let samples = events.entry(key.to_owned()).or_default();
        samples.retain(|(at, _)| now.saturating_duration_since(*at) < window);
        let used: u64 = samples.iter().map(|(_, size)| *size).sum();
        if bytes > limit || used.saturating_add(bytes) > limit {
            return false;
        }
        if bytes > 0 {
            samples.push((now, bytes));
        }
        true
    }
}

fn rates() -> &'static Rates {
    static RATES: std::sync::OnceLock<Rates> = std::sync::OnceLock::new();
    RATES.get_or_init(Rates::default)
}

/// Whether `bytes` fit in `credential`'s window. A fit is recorded.
pub(super) fn admit(credential: &str, bytes: u64, limit: u64, window_secs: u64) -> bool {
    rates().admit(
        credential,
        Instant::now(),
        bytes,
        limit,
        Duration::from_secs(window_secs),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_past_the_rate_is_refused_and_names_no_extra_bytes() {
        let rates = Rates::default();
        let now = Instant::now();
        let window = Duration::from_secs(10);
        assert!(rates.admit("cred", now, 5, 8, window));
        assert!(!rates.admit("cred", now, 4, 8, window));
        assert!(rates.admit("other", now, 4, 8, window));
        assert!(rates.admit("cred", now + Duration::from_secs(11), 8, 8, window));
    }

    #[test]
    fn one_write_larger_than_the_rate_is_refused() {
        let rates = Rates::default();
        assert!(!rates.admit("cred", Instant::now(), 9, 8, Duration::from_secs(10)));
    }
}

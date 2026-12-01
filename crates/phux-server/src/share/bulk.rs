//! Bulk-delete hold. More than `limit` removals from one credential inside
//! the window are held until `phux share confirm`, which is a held-action
//! approval (ADR-0128).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use phux_protocol::share::ShareRequest;
use phux_protocol::wire::frame::Command;

/// Removals one credential has completed, pruned to the window.
#[derive(Debug, Default)]
pub(super) struct Removes {
    events: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Removes {
    /// Whether another removal would be the one past `limit` inside `window`.
    fn should_hold(&self, key: &str, now: Instant, limit: u32, window: Duration) -> bool {
        let Ok(events) = self.events.lock() else {
            return false;
        };
        count(events.get(key), now, window) >= usize::try_from(limit).unwrap_or(usize::MAX)
    }

    /// Record one completed removal.
    fn record(&self, key: &str, now: Instant, window: Duration) {
        let Ok(mut events) = self.events.lock() else {
            return;
        };
        let times = events.entry(key.to_owned()).or_default();
        times.retain(|at| now.saturating_duration_since(*at) < window);
        times.push(now);
    }
}

fn count(times: Option<&Vec<Instant>>, now: Instant, window: Duration) -> usize {
    times.map_or(0, |times| {
        times
            .iter()
            .filter(|at| now.saturating_duration_since(**at) < window)
            .count()
    })
}

fn window() -> &'static Removes {
    static WINDOW: std::sync::OnceLock<Removes> = std::sync::OnceLock::new();
    WINDOW.get_or_init(Removes::default)
}

/// Whether `command` is a share removal that has to wait for confirm.
pub(super) fn hold_share_rm(
    command: &Command,
    credential: &str,
    limit: u32,
    window_secs: u64,
) -> bool {
    if !matches!(
        command,
        Command::Share {
            request: ShareRequest::Rm { .. },
            ..
        }
    ) {
        return false;
    }
    window().should_hold(
        credential,
        Instant::now(),
        limit,
        Duration::from_secs(window_secs),
    )
}

/// Count one removal that finished.
pub(super) fn record_remove(credential: &str, window_secs: u64) {
    window().record(credential, Instant::now(), Duration::from_secs(window_secs));
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn window_of(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    #[test]
    fn twenty_removals_run_and_the_next_is_held() {
        let removes = Removes::default();
        let now = Instant::now();
        let window = window_of(10);
        for _ in 0..20 {
            assert!(!removes.should_hold("cred", now, 20, window));
            removes.record("cred", now, window);
        }
        assert!(removes.should_hold("cred", now, 20, window));
        assert!(!removes.should_hold("other", now, 20, window));
    }

    #[test]
    fn a_removal_outside_the_window_does_not_count() {
        let removes = Removes::default();
        let now = Instant::now();
        let window = window_of(10);
        let old = now.checked_sub(Duration::from_secs(11)).unwrap();
        for _ in 0..20 {
            removes.record("cred", old, window);
        }
        assert!(!removes.should_hold("cred", now, 20, window));
    }

    #[test]
    fn confirming_one_held_removal_does_not_open_the_window() {
        let removes = Removes::default();
        let now = Instant::now();
        let window = window_of(10);
        for _ in 0..20 {
            removes.record("cred", now, window);
        }
        assert!(removes.should_hold("cred", now, 20, window));
        removes.record("cred", now, window);
        assert!(removes.should_hold("cred", now, 20, window));
    }

    #[test]
    fn only_a_share_removal_is_held() {
        let now_key = format!("hold-{}", std::process::id());
        let rm = Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Rm {
                path: "note".to_owned(),
                base_rev: None,
            },
        };
        let ls = Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Ls {
                prefix: String::new(),
            },
        };
        assert!(!hold_share_rm(&ls, &now_key, 20, 10));
        for _ in 0..20 {
            record_remove(&now_key, 10);
        }
        assert!(hold_share_rm(&rm, &now_key, 20, 10));
        assert!(!hold_share_rm(&ls, &now_key, 20, 10));
    }
}

//! Per-share wakeups for the change feed.
//!
//! Each share has its own notify and a published head. A waiter reads the
//! head before it takes a database lock, and a poke never rewinds that head.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use tokio::sync::Notify;

pub(super) struct Hub {
    notify: Notify,
    /// Highest committed sequence. Waiters read this before taking a lock.
    head: AtomicU64,
}

static HUBS: Mutex<Option<HashMap<String, std::sync::Arc<Hub>>>> = Mutex::new(None);

fn hubs() -> std::sync::MutexGuard<'static, Option<HashMap<String, std::sync::Arc<Hub>>>> {
    HUBS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hub(key: &str) -> std::sync::Arc<Hub> {
    let mut guard = hubs();
    let map = guard.get_or_insert_with(HashMap::new);
    let hub = map
        .entry(key.to_owned())
        .or_insert_with(|| {
            std::sync::Arc::new(Hub {
                notify: Notify::new(),
                head: AtomicU64::new(0),
            })
        })
        .clone();
    drop(guard);
    hub
}

/// Remember `head` without waking anyone. Opening a store does this so a
/// waiter can see rows that were committed before it subscribed.
pub(super) fn note_head(key: &str, head: u64) {
    let hub = hub(key);
    hub.head.fetch_max(head, Ordering::Release);
}

/// How many times one share was woken. A batched scan wakes once.
#[cfg(test)]
pub(super) fn pokes_for(key: &str) -> u64 {
    poke_counts()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
fn poke_counts() -> &'static Mutex<HashMap<String, u64>> {
    static POKES: std::sync::LazyLock<Mutex<HashMap<String, u64>>> =
        std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
    &POKES
}

/// Wake only the waiters of `key`, after publishing `head`.
pub(super) fn poke(key: &str, head: u64) {
    #[cfg(test)]
    {
        *poke_counts()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.to_owned())
            .or_insert(0) += 1;
    }
    let hub = hub(key);
    hub.head.fetch_max(head, Ordering::Release);
    hub.notify.notify_waiters();
}

/// The notify for one share. Two keys do not share a notify.
pub(super) fn wake(key: &str) -> std::sync::Arc<Hub> {
    hub(key)
}

impl Hub {
    pub(super) fn head(&self) -> u64 {
        self.head.load(Ordering::Acquire)
    }

    pub(super) fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.notify.notified()
    }
}

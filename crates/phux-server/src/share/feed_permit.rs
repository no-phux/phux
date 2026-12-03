//! Per-connection and server-wide change-feed wait admission.

/// Change-feed waits per connection. Checkout and credentials do not share it.
pub(crate) const FEED_PER_CONNECTION: usize = 4;

pub(crate) struct FeedPermit {
    client: crate::state::ClientId,
    _slot: tokio::sync::OwnedSemaphorePermit,
}

static FEED_POOL: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(32)));
static FEED_HELD: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<crate::state::ClientId, usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub(crate) fn try_feed_permit(client: crate::state::ClientId) -> Option<FeedPermit> {
    let mut held = FEED_HELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = held.entry(client).or_insert(0);
    if *count >= FEED_PER_CONNECTION {
        return None;
    }
    let slot = FEED_POOL.clone().try_acquire_owned().ok()?;
    *count += 1;
    Some(FeedPermit {
        client,
        _slot: slot,
    })
}

impl Drop for FeedPermit {
    fn drop(&mut self) {
        let mut held = FEED_HELD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = held.get_mut(&self.client) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                held.remove(&self.client);
            }
        }
    }
}

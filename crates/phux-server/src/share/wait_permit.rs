//! Admission of commands that wait for news, per connection and server-wide.

/// Of one connection. Commands that answer at once do not share it.
pub(crate) const WAITS_PER_CONNECTION: usize = 16;

pub(crate) struct WaitPermit {
    client: crate::state::ClientId,
    _slot: tokio::sync::OwnedSemaphorePermit,
}

static WAITS: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(128)));
static HELD: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<crate::state::ClientId, usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub(crate) fn try_wait_permit(client: crate::state::ClientId) -> Option<WaitPermit> {
    let mut held = HELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = held.entry(client).or_insert(0);
    if *count >= WAITS_PER_CONNECTION {
        return None;
    }
    let slot = WAITS.clone().try_acquire_owned().ok()?;
    *count += 1;
    Some(WaitPermit {
        client,
        _slot: slot,
    })
}

impl Drop for WaitPermit {
    fn drop(&mut self) {
        let mut held = HELD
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

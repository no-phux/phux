//! Input lease acquire, expiry, and release.

/// Counts live lease-expiry tasks for `lease_expiry_task_tests`; an abort
/// drops it too.
#[cfg(test)]
struct LiveExpiryTaskGuard(std::sync::Arc<std::sync::atomic::AtomicUsize>);

#[cfg(test)]
impl LiveExpiryTaskGuard {
    pub(in crate::runtime) fn new(counter: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Self {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(counter)
    }
}

#[cfg(test)]
impl Drop for LiveExpiryTaskGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

//! In-memory uploads for every share, keyed by the database path.
//!
//! A command that takes the parked store must not hide them from the next chunk.

use phux_protocol::share::ShareAnswer;

use super::Pending;

#[derive(Default)]
struct ShareLive {
    stages: std::collections::HashMap<String, Pending>,
    /// Bytes a one-shot publish has claimed and not yet released.
    reserved: u64,
}

fn stage_pool() -> &'static std::sync::Mutex<std::collections::HashMap<String, ShareLive>> {
    static STAGES: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, ShareLive>>,
    > = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    &STAGES
}

impl super::super::ShareStore {
    pub(super) fn with_stages<T>(
        &self,
        body: impl FnOnce(&mut std::collections::HashMap<String, Pending>, &mut u64) -> T,
    ) -> T {
        let mut all = stage_pool()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let share = self.key.clone();
        let out = {
            let live = all.entry(share.clone()).or_default();
            body(&mut live.stages, &mut live.reserved)
        };
        if all
            .get(&share)
            .is_some_and(|live| live.stages.is_empty() && live.reserved == 0)
        {
            all.remove(&share);
        }
        out
    }

    /// Claim `len` bytes of the share quota until [`Self::release_publish`].
    pub(in crate::share) fn reserve_publish(
        &self,
        path: &str,
        len: u64,
    ) -> Result<(), ShareAnswer> {
        self.with_stages(|stages, reserved| {
            let live = stages.values().map(|pending| pending.written).sum::<u64>() + *reserved;
            if let Some(answer) = self.quota_with_live(path, len, live) {
                return Err(answer);
            }
            *reserved = reserved.saturating_add(len);
            Ok(())
        })
    }

    pub(in crate::share) fn release_publish(&self, len: u64) {
        self.with_stages(|_stages, reserved| {
            *reserved = reserved.saturating_sub(len);
        });
    }
}

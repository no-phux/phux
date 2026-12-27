//! Hub-side satellite lease ownership, acquire markers, and mirror ordering.

use super::Federation;

impl Federation {
    /// Entries in the satellite lease-mirror ordering state.
    #[cfg(test)]
    pub(crate) fn satellite_lease_mirror_entries(&self) -> usize {
        self.last_mirrored_seq.len() + self.acquire_pending.len()
    }
}

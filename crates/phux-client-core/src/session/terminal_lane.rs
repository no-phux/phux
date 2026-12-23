//! The Terminal lane: one engine replica per generation.
//!
//! Staging, READY and publication live in [`bootstrap`](super::bootstrap)
//! and live output in [`output`](super::output); this module is the lane's
//! state and the rails it shares with every other kind.

use phux_protocol::{BootstrapProfile, BootstrapStreamProfile, ResourceId};

use super::lane::{AttachSignal, BeginFrame};
use super::staging_rules::GenerationFence;
use super::{
    EffectBuffer, EngineAdapter, GenerationId, KernelError, Replica, Staging, TombstoneRecord,
    generation_of, profile_matches, retained_engine_effect_bytes,
};

pub(super) struct TerminalState<R> {
    pub(super) published: Option<Replica<R>>,
    pub(super) staging: Option<Staging<R>>,
    pub(super) retired: GenerationFence,
}

impl<R> Default for TerminalState<R> {
    fn default() -> Self {
        Self {
            published: None,
            staging: None,
            retired: GenerationFence::default(),
        }
    }
}

/// A Terminal replica is bound to the connection profile and needs a
/// non-empty canonical geometry; both are checked before any lane state.
pub(super) const fn admit_begin<X>(
    selected: BootstrapProfile,
    lag_screens: bool,
    frame: &BeginFrame,
) -> Result<(), KernelError<X>> {
    // A lagging native stream may switch to state sync (`HELLO.LAG_SCREENS`).
    let lag_screen = lag_screens
        && matches!(selected, BootstrapProfile::NativeState { .. })
        && matches!(
            frame.profile,
            BootstrapStreamProfile::SynthesizedVtStateSync
        );
    if !lag_screen && !profile_matches(selected, frame.profile) {
        return Err(KernelError::ProfileMismatch {
            selected,
            incoming: frame.profile,
        });
    }
    if frame.geometry.cols == 0 || frame.geometry.rows == 0 {
        return Err(KernelError::InvalidGeometry {
            cols: frame.geometry.cols,
            rows: frame.geometry.rows,
        });
    }
    Ok(())
}

impl<R> TerminalState<R> {
    pub(super) fn published_matches(&self, generation: GenerationId) -> bool {
        self.published
            .as_ref()
            .is_some_and(|replica| generation_of(&replica.key) == generation)
    }

    pub(super) fn staging_matches(&self, generation: GenerationId) -> bool {
        self.staging
            .as_ref()
            .is_some_and(|staging| generation_of(&staging.key) == generation)
    }

    pub(super) fn on_tombstone(
        &mut self,
        generation: GenerationId,
        record: TombstoneRecord,
    ) -> AttachSignal {
        self.retired.tombstone(generation, record);
        if self.staging_matches(generation) {
            self.staging = None;
        }
        if self.published_matches(generation) {
            AttachSignal::Unresolved {
                pending_removal: false,
            }
        } else {
            AttachSignal::Unchanged
        }
    }

    pub(super) fn staged_accounting(&self) -> Option<(usize, usize)> {
        self.staging
            .as_ref()
            .map(|staging| (staging.accepted_bytes, staging.accepted_chunks))
    }

    pub(super) fn expired_staging(&self, now_ms: u64) -> Option<GenerationId> {
        let staging = self.staging.as_ref()?;
        staging
            .clock
            .expired(staging.accepted_bytes, now_ms)
            .then(|| generation_of(&staging.key))
    }

    pub(super) fn deadline_ms(&self) -> Option<u64> {
        let staging = self.staging.as_ref()?;
        Some(staging.clock.deadline_ms(staging.accepted_bytes))
    }

    pub(super) fn retire_for_limit(
        &mut self,
        resource_id: &ResourceId,
        generation: GenerationId,
        effects: &mut EffectBuffer,
    ) {
        let last_valid_seq = self.staging.take().map_or(0, |staging| staging.base_seq);
        self.retired
            .retire_for_codec_failure(resource_id, generation, last_valid_seq, effects);
    }

    pub(super) fn retained_staging_bytes<E: EngineAdapter<Replica = R>>(
        &self,
        adapter: &E,
    ) -> usize {
        self.staging.as_ref().map_or(0, |staging| {
            staging
                .accepted_bytes
                .saturating_add(adapter.bootstrap_staging_bytes(&staging.engine))
                .saturating_add(retained_engine_effect_bytes(
                    staging.pending_effects.capacity(),
                    &staging.pending_effects,
                ))
        })
    }
}

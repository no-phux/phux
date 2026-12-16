//! Admission and retirement rules every lane shares: Terminal replicas,
//! `AgentSession` records and documents.

use std::collections::HashMap;

use phux_protocol::ResourceId;
use phux_protocol::wire::frame::TombstoneReason;

use super::lane::ChunkFrame;
use super::{
    EffectBuffer, GenerationId, KernelEffect, KernelError, KernelStatus,
    MAX_BOOTSTRAP_STAGING_BYTES, MAX_BOOTSTRAP_STAGING_CHUNKS, MAX_BOOTSTRAP_STAGING_IDLE_MS,
    MIN_BOOTSTRAP_STAGING_BYTES_PER_SEC, TombstoneRecord, retired_error,
};

/// When one staging generation began and when its last chunk arrived.
///
/// A cut's wire time grows with its size, so no fixed lifetime suits both a
/// small cut and a large one on a slow link. A cut expires instead when no
/// chunk arrived for [`MAX_BOOTSTRAP_STAGING_IDLE_MS`], or when its age
/// passes that window plus the time its staged bytes take at
/// [`MIN_BOOTSTRAP_STAGING_BYTES_PER_SEC`]: a silent or trickling peer
/// still cannot pin staging, and the byte ceiling bounds the longest cut.
#[derive(Debug, Clone, Copy)]
pub(super) struct StagingClock {
    started_at_ms: u64,
    progress_at_ms: u64,
}

impl StagingClock {
    pub(super) const fn start(now_ms: u64) -> Self {
        Self {
            started_at_ms: now_ms,
            progress_at_ms: now_ms,
        }
    }

    /// A chunk was accepted at `now_ms`.
    pub(super) fn progress(&mut self, now_ms: u64) {
        self.progress_at_ms = self.progress_at_ms.max(now_ms);
    }

    /// The first millisecond at which a cut holding `staged_bytes` has
    /// stalled.
    pub(super) fn deadline_ms(self, staged_bytes: usize) -> u64 {
        let transfer_ms = u64::try_from(staged_bytes)
            .unwrap_or(u64::MAX)
            .saturating_mul(1_000)
            / MIN_BOOTSTRAP_STAGING_BYTES_PER_SEC;
        let idle = self
            .progress_at_ms
            .saturating_add(MAX_BOOTSTRAP_STAGING_IDLE_MS);
        let rate = self
            .started_at_ms
            .saturating_add(MAX_BOOTSTRAP_STAGING_IDLE_MS)
            .saturating_add(transfer_ms);
        idle.min(rate).saturating_add(1)
    }

    /// Whether a cut holding `staged_bytes` has stalled by `now_ms`.
    pub(super) fn expired(self, staged_bytes: usize, now_ms: u64) -> bool {
        now_ms >= self.deadline_ms(staged_bytes)
    }
}

/// Whether staged totals, including the chunk being admitted, fit the
/// connection-wide bootstrap ceilings.
pub(super) const fn within_staging_ceilings(bytes: usize, chunks: usize) -> bool {
    bytes <= MAX_BOOTSTRAP_STAGING_BYTES && chunks <= MAX_BOOTSTRAP_STAGING_CHUNKS
}

/// Contiguous `chunk_seq`, then the connection budget and staging clock.
/// Include the incoming payload in the clock check: its transfer is progress.
pub(super) fn chunk_admission<E>(
    frame: &ChunkFrame<'_>,
    accepted_chunks: usize,
    clock: StagingClock,
    staged_bytes: usize,
    now_ms: u64,
) -> Result<(), KernelError<E>> {
    let chunk_seq = frame.chunk_seq;
    let total = staged_bytes.saturating_add(frame.payload.len());
    // Chunks start at zero and only contiguous chunks advance the count.
    match u32::try_from(accepted_chunks) {
        Err(_) => Err(KernelError::ChunkSequenceExhausted),
        Ok(expected) if chunk_seq < expected => Err(KernelError::DuplicateChunk {
            expected,
            actual: chunk_seq,
        }),
        Ok(expected) if chunk_seq > expected => Err(KernelError::ChunkGap {
            expected,
            actual: chunk_seq,
        }),
        Ok(_) if !frame.usage_allowed || clock.expired(total, now_ms) => {
            Err(KernelError::BootstrapStagingLimitExceeded)
        }
        Ok(_) => Ok(()),
    }
}

/// The generations one lane has retired; a retired generation takes no
/// further frame.
#[derive(Default)]
pub(super) struct GenerationFence(HashMap<GenerationId, TombstoneRecord>);

impl GenerationFence {
    pub(super) fn contains(&self, generation: GenerationId) -> bool {
        self.0.contains_key(&generation)
    }

    pub(super) fn get(&self, generation: GenerationId) -> Option<TombstoneRecord> {
        self.0.get(&generation).copied()
    }

    /// Refuse a frame for a generation this lane already retired.
    pub(super) fn reject<E>(
        &self,
        resource_id: &ResourceId,
        generation: GenerationId,
    ) -> Result<(), KernelError<E>> {
        if self.contains(generation) {
            Err(retired_error(resource_id, generation))
        } else {
            Ok(())
        }
    }

    /// Fence `generation`; an earlier fence stands.
    pub(super) fn tombstone(&mut self, generation: GenerationId, record: TombstoneRecord) {
        self.0.entry(generation).or_insert(record);
    }

    /// Fence `generation`, replacing an earlier fence.
    pub(super) fn retire(
        &mut self,
        generation: GenerationId,
        reason: TombstoneReason,
        last_valid_seq: u64,
    ) {
        let record = TombstoneRecord {
            reason,
            last_valid_seq,
        };
        self.0.insert(generation, record);
    }

    /// Fence a generation a newer one replaced; an earlier fence stands.
    pub(super) fn fence_replaced(&mut self, generation: GenerationId, last_valid_seq: u64) {
        let reason = TombstoneReason::ExplicitReattach;
        self.tombstone(
            generation,
            TombstoneRecord {
                reason,
                last_valid_seq,
            },
        );
    }

    /// Fence `generation` as a codec failure and ask the host to recut it.
    pub(super) fn retire_for_codec_failure(
        &mut self,
        resource_id: &ResourceId,
        generation: GenerationId,
        last_valid_seq: u64,
        effects: &mut EffectBuffer,
    ) {
        self.retire(generation, TombstoneReason::CodecFailure, last_valid_seq);
        effects.push(KernelEffect::Status(KernelStatus::ResyncRequired {
            terminal_id: resource_id.clone(),
            stream_id: generation.stream_id,
            bootstrap_id: generation.bootstrap_id,
            reason: TombstoneReason::CodecFailure,
        }));
    }
}

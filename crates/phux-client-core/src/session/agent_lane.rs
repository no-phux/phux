//! The `AgentSession` lane: a record stream with no replica.
//!
//! [`AgentStream`] owns the decoder, sequence fence and log; this is how
//! the kernel's lane dispatch drives it.

use super::lane::{AttachSignal, BeginFrame, ChunkFrame, LaneCx, OutputFrame, ReadyFrame};
use super::{AgentStream, EffectBuffer, EngineAdapter, GenerationId, KernelEffect, KernelError};

impl AgentStream {
    pub(super) fn expired_staging(&self, now_ms: u64) -> Option<GenerationId> {
        let (generation, clock, staged_bytes) = self.staging_clock()?;
        clock.expired(staged_bytes, now_ms).then_some(generation)
    }

    pub(super) fn deadline_ms(&self) -> Option<u64> {
        let (_, clock, staged_bytes) = self.staging_clock()?;
        Some(clock.deadline_ms(staged_bytes))
    }

    pub(super) fn on_begin<E: EngineAdapter>(
        &mut self,
        cx: &LaneCx<'_, E>,
        frame: &BeginFrame,
    ) -> Result<(), KernelError<E::Error>> {
        self.begin(
            cx.resource_id,
            frame.generation.stream_id,
            frame.generation.bootstrap_id,
            frame.profile,
            frame.base_seq,
            cx.now_ms,
        )
    }

    pub(super) fn on_chunk<E: EngineAdapter>(
        &mut self,
        cx: &LaneCx<'_, E>,
        frame: &ChunkFrame<'_>,
        effects: &mut EffectBuffer,
    ) -> Result<(), KernelError<E::Error>> {
        self.accept_chunk(
            cx.resource_id,
            frame.generation,
            frame.chunk_seq,
            frame.payload,
            frame.usage_allowed,
            cx.now_ms,
            effects,
        )
    }

    pub(super) fn on_ready<E: EngineAdapter>(
        &mut self,
        cx: &mut LaneCx<'_, E>,
        frame: &ReadyFrame<'_>,
        effects: &mut EffectBuffer,
    ) -> Result<(), KernelError<E::Error>> {
        let publication =
            self.commit_ready(cx.resource_id, frame.generation, cx.now_ms, effects)?;
        effects.push(KernelEffect::AgentPublication(publication));
        cx.attach = AttachSignal::Resolved;
        Ok(())
    }

    pub(super) fn on_output<E: EngineAdapter>(
        &mut self,
        cx: &LaneCx<'_, E>,
        frame: &OutputFrame<'_>,
        effects: &mut EffectBuffer,
    ) -> Result<(), KernelError<E::Error>> {
        let publication = self.commit_live(
            cx.resource_id,
            frame.generation,
            frame.seq,
            frame.payload,
            effects,
        )?;
        effects.push(KernelEffect::AgentPublication(publication));
        Ok(())
    }
}

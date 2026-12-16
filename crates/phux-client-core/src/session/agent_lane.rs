//! The `AgentSession` lane: a record stream with no replica.
//!
//! [`AgentStream`] owns the decoder, sequence fence and log; this is how
//! the kernel's lane dispatch drives it.

use super::lane::{AttachSignal, ChunkFrame, LaneCx, OutputFrame, ReadyFrame};
use super::{AgentStream, EffectBuffer, EngineAdapter, KernelEffect, KernelError};

impl AgentStream {
    pub(super) fn on_chunk<E: EngineAdapter>(
        &mut self,
        cx: &LaneCx<'_, E>,
        frame: &ChunkFrame<'_>,
        effects: &mut EffectBuffer,
    ) -> Result<(), KernelError<E::Error>> {
        self.accept_chunk(cx.resource_id, frame, cx.now_ms, effects)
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

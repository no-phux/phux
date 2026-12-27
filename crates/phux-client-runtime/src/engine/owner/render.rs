//! The frame of one presentation, from its terminal's one projection.

use super::{
    EngineError, GridBuffer, GridDamage, GridFrame, Owner, ProjectorSlot, ResourceId, monotonic_ms,
};

impl Owner {
    /// The sole dirty reader survives every view switch, including failure.
    pub(super) fn render_and_publish(&mut self, id: &ResourceId) -> Result<bool, EngineError> {
        let Some((token, geometry, stream, bootstrap, sequence)) = self.replica_identity(id) else {
            return Ok(false);
        };
        if self.hold_output(id, token)? {
            return Ok(false);
        }
        self.ensure_projector(id, token, geometry)?;
        self.install_presentation(id)?;
        let Some(mut slot) = self.projectors.remove(id) else {
            return Ok(false);
        };
        // Damage belongs to the projector's last reader. A switch between the
        // default presentation and an independent view needs a full frame;
        // skipped publications within one view are checked by the painter's
        // generation guard.
        let full = !slot.valid || slot.reader != self.active_view;
        slot.reader = self.active_view;
        let _timed = crate::perf::PROJECT.timer();
        let projected = self.project_frame(id, &mut slot, full, (stream, bootstrap, sequence));
        slot.valid = projected.is_ok();
        self.projectors.insert(id.clone(), slot);
        self.finish_projection(id, projected)?;
        Ok(true)
    }

    /// A failed projection/publication invalidates incremental row damage.
    fn finish_projection(
        &mut self,
        id: &ResourceId,
        projected: Result<GridFrame, EngineError>,
    ) -> Result<(), EngineError> {
        let result = projected.and_then(|frame| self.publish_frame(id, frame));
        if result.is_err() {
            if let Some(slot) = self.projectors.get_mut(id) {
                slot.valid = false;
            }
            crate::perf::PROJECT_ERRORS.incr();
        }
        result?;
        crate::perf::PUBLISHED.incr();
        Ok(())
    }

    fn project_frame(
        &mut self,
        id: &ResourceId,
        slot: &mut ProjectorSlot,
        full: bool,
        generation: (u64, u64, u64),
    ) -> Result<GridFrame, EngineError> {
        let _timed = crate::perf::PROJECT_GRID.timer();
        let scrolled = self.presentation_mut(id)?.scrolled;
        let buffer = self.presentation_mut(id)?.retired.reuse();
        let terminal = self.terminal(id)?;
        let alternate = matches!(
            terminal.active_screen(),
            Ok(libghostty_vt::screen::Screen::Alternate)
        );
        let mut frame = slot.projection.project(
            id,
            terminal,
            slot.token,
            buffer.unwrap_or_else(|| {
                crate::perf::BUFFER_FRESH.incr();
                GridBuffer::default()
            }),
        )?;
        (frame.stream_id, frame.bootstrap_id, frame.last_seq) = generation;
        frame.scrolled = scrolled;
        // Publication has no metadata-only damage channel. Multi-view damage
        // is conservative because the cache's last reader may be another
        // view; default-only row damage remains exact.
        if full || frame.damage == GridDamage::Clean {
            frame.damage = GridDamage::Full;
        }
        if full {
            frame.buffer.row_dirty.fill(true);
        }
        let underline = self.prediction_underline;
        let presentation = self.presentation_mut(id)?;
        presentation.predictor.set_underline(underline);
        presentation.predictor.apply(
            frame.cols,
            frame.rows,
            alternate,
            &mut frame.cursor,
            &mut frame.buffer,
            monotonic_ms(),
        );
        Ok(frame)
    }

    fn publish_frame(&mut self, id: &ResourceId, frame: GridFrame) -> Result<(), EngineError> {
        let _timed = crate::perf::PUBLISH_SWAP.timer();
        let previous = match self.active_view {
            Some(view) => self.publication.publish_view(view, frame),
            None => self.publication.publish(id, frame),
        };
        if let Some(previous) = previous {
            self.presentation_mut(id)?.retired.retire(previous);
        }
        Ok(())
    }
}

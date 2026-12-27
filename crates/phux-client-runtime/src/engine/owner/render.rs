//! One terminal-scoped render cache, with independently owned frame buffers.

use super::{
    Arc, EngineError, GridBuffer, GridDamage, GridFrame, Owner, ProjectorSlot, ResourceId, Rgb,
    Scrollbar, apply_default_colors, engine_error, monotonic_ms, terminal_defaults,
};
use crate::publication::FrameColors;

fn frame_colors(colors: &libghostty_vt::render::Colors) -> FrameColors {
    let rgb = |color: libghostty_vt::color::Rgb| Rgb {
        r: color.r,
        g: color.g,
        b: color.b,
    };
    FrameColors {
        background: rgb(colors.background),
        foreground: rgb(colors.foreground),
        has_background: false,
        has_foreground: false,
        reversed: false,
        cursor: colors.cursor.map(rgb),
        palette: Box::new(colors.palette.map(rgb)),
    }
}

/// Frames a presentation published and has since replaced, kept until every
/// consumer lets go so a later projection refills their buffers instead of
/// allocating. A painter holds the frame it painted until it paints the next
/// one, which is after the publication that replaces it, so the buffer
/// usually comes back one projection later.
#[derive(Default)]
pub(super) struct RetiredFrames(Vec<Arc<GridFrame>>);

impl RetiredFrames {
    /// Frames kept at once. The oldest goes when a newer one arrives, and
    /// its buffer is freed by whichever consumer drops it last.
    const LIMIT: usize = 2;

    fn retire(&mut self, frame: Arc<GridFrame>) {
        if self.0.len() == Self::LIMIT {
            self.0.remove(0);
        }
        self.0.push(frame);
    }

    /// The buffer of a retired frame no consumer holds any more. The
    /// publication table keeps no weak references, so a count of one is this
    /// list's own.
    fn reuse(&mut self) -> Option<GridBuffer> {
        let index = self
            .0
            .iter()
            .position(|frame| Arc::strong_count(frame) == 1)?;
        Arc::try_unwrap(self.0.remove(index))
            .ok()
            .map(|frame| frame.buffer)
    }

    /// Drop retired frames no consumer holds.
    ///
    /// A cell-pitch republish runs before the first acquire, so the frame it
    /// replaces has no holder. Leaving it here would let the next projection
    /// reuse it. That projection is the first frame of a cold redraw, which
    /// is budgeted as one fresh buffer (`runtime.buffer_fresh` on the
    /// headless sparse, wide-redraw, and window-stream phases). A frame a
    /// painter still holds stays, and becomes reusable once the painter
    /// drops it.
    pub(super) fn discard_unheld(&mut self) {
        self.0.retain(|frame| Arc::strong_count(frame) > 1);
    }
}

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
        let terminal = self.terminal(id)?;
        let defaults = terminal_defaults(terminal)?;
        let alternate = matches!(
            terminal.active_screen(),
            Ok(libghostty_vt::screen::Screen::Alternate)
        );
        let bar = terminal
            .scrollbar()
            .map_err(|error| engine_error(format!("scrollbar: {error}")))?;
        // A scrolled-back viewport also carries the row below it, so a
        // consumer can scroll by less than a row without another turn.
        let fringe = fringe_row(bar);
        let (snapshot, images) = slot
            .projector
            .project_with_fringe_and_snapshot(terminal, slot.token, fringe, |snapshot| {
                slot.images.project(terminal, snapshot).map_err(Into::into)
            })
            .map_err(|error| engine_error(error.to_string()))?;
        let mut colors = frame_colors(&snapshot.colors);
        apply_default_colors(&mut colors, defaults);
        let mut frame = GridFrame {
            terminal_id: id.clone(),
            generation: 0,
            stream_id: generation.0,
            bootstrap_id: generation.1,
            last_seq: generation.2,
            cols: snapshot.cols,
            rows: snapshot.rows,
            cursor: snapshot.cursor,
            scrollbar: Scrollbar {
                total: bar.total,
                offset: bar.offset,
                len: bar.len,
            },
            scrolled: self.presentation_mut(id)?.scrolled,
            colors,
            images,
            // Publication has no metadata-only damage channel. Multi-view
            // damage is conservative because the cache's last reader may be
            // another view; default-only row damage remains exact.
            damage: match (full, snapshot.damage) {
                (true, _) | (_, GridDamage::Clean) => GridDamage::Full,
                (_, damage) => damage,
            },
            buffer: self
                .presentation_mut(id)?
                .retired
                .reuse()
                .unwrap_or_else(|| {
                    crate::perf::BUFFER_FRESH.incr();
                    GridBuffer::default()
                }),
        };
        slot.projector.swap_buffer(&mut frame.buffer);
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

fn fringe_row(bar: libghostty_vt::terminal::Scrollbar) -> Option<u32> {
    let below = bar.offset.saturating_add(bar.len);
    (below < bar.total)
        .then(|| u32::try_from(below).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publication::{Cursor, FrameColors};

    fn frame() -> Arc<GridFrame> {
        Arc::new(GridFrame {
            terminal_id: ResourceId::local(1),
            generation: 1,
            stream_id: 1,
            bootstrap_id: 1,
            last_seq: 0,
            cols: 1,
            rows: 1,
            cursor: Cursor::default(),
            scrollbar: Scrollbar::default(),
            scrolled: 0,
            colors: FrameColors::default(),
            images: Vec::new(),
            damage: GridDamage::Full,
            buffer: GridBuffer::default(),
        })
    }

    #[test]
    fn discard_unheld_keeps_only_frames_a_consumer_holds() {
        let mut retired = RetiredFrames::default();
        let held = frame();
        retired.retire(Arc::clone(&held));
        retired.retire(frame());
        retired.discard_unheld();
        assert!(
            retired.reuse().is_none(),
            "an unheld pitch frame must not satisfy the next redraw"
        );
        drop(held);
        assert!(
            retired.reuse().is_some(),
            "a frame the painter released stays reusable"
        );
    }
}

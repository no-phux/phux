//! A terminal's viewport as a frame to paint.

use std::sync::Arc;

use libghostty_vt::Terminal;
use phux_client_core::grid::GridProjector;
use phux_protocol::ResourceId;

use crate::engine::EngineError;
use crate::publication::{FrameColors, GridBuffer, GridFrame, Rgb, Scrollbar};

mod images;

fn failed(why: impl std::fmt::Display) -> EngineError {
    EngineError::Engine(why.to_string())
}

/// What draws one terminal, and remembers what it drew, so that the next
/// frame says which rows changed.
pub(crate) struct Projection {
    projector: GridProjector,
    images: images::Images,
}

impl Projection {
    pub(crate) fn new() -> Result<Self, EngineError> {
        let projector = GridProjector::new()
            .map_err(|error| failed(format!("render state allocation failed: {error}")))?;
        Ok(Self {
            projector,
            images: images::Images::default(),
        })
    }

    /// The viewport of `terminal` in `buffer`. The caller fills in the
    /// generation and how far it was scrolled. `token` tells a terminal from
    /// the one before.
    pub(crate) fn project(
        &mut self,
        id: &ResourceId,
        terminal: &Terminal<'static>,
        token: u128,
        buffer: GridBuffer,
    ) -> Result<GridFrame, EngineError> {
        let defaults = terminal_defaults(terminal)?;
        let bar = terminal
            .scrollbar()
            .map_err(|error| failed(format!("scrollbar: {error}")))?;
        // A scrolled-back viewport also carries the row below it, so a
        // consumer can scroll by less than a row without another turn.
        let fringe = fringe_row(bar);
        let (snapshot, images) = self
            .projector
            .project_with_fringe_and_snapshot(terminal, token, fringe, |snapshot| {
                self.images.project(terminal, snapshot).map_err(Into::into)
            })
            .map_err(failed)?;
        let mut colors = frame_colors(&snapshot.colors);
        apply_default_colors(&mut colors, defaults);
        let mut frame = GridFrame {
            terminal_id: id.clone(),
            generation: 0,
            stream_id: 0,
            bootstrap_id: 0,
            last_seq: 0,
            cols: snapshot.cols,
            rows: snapshot.rows,
            cursor: snapshot.cursor,
            scrollbar: Scrollbar {
                total: bar.total,
                offset: bar.offset,
                len: bar.len,
            },
            scrolled: 0,
            colors,
            images,
            damage: snapshot.damage,
            buffer,
        };
        self.projector.swap_buffer(&mut frame.buffer);
        Ok(frame)
    }
}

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

fn terminal_defaults(
    terminal: &libghostty_vt::Terminal<'_>,
) -> Result<(Option<Rgb>, Option<Rgb>, bool), EngineError> {
    use libghostty_vt::mode::Mode;
    let map = |color: libghostty_vt::color::Rgb| Rgb {
        r: color.r,
        g: color.g,
        b: color.b,
    };
    let mut foreground = terminal.fg_color().map_err(failed)?.map(map);
    let mut background = terminal.bg_color().map_err(failed)?.map(map);
    let reversed = terminal.mode(Mode::REVERSE_COLORS).map_err(failed)?;
    if reversed {
        std::mem::swap(&mut foreground, &mut background);
    }
    Ok((foreground, background, reversed))
}

const fn apply_default_colors(
    colors: &mut FrameColors,
    defaults: (Option<Rgb>, Option<Rgb>, bool),
) {
    colors.has_foreground = defaults.0.is_some();
    colors.has_background = defaults.1.is_some();
    colors.reversed = defaults.2;
    // Ghostty's render state keeps the last colours it had when the defaults
    // are unset, as after a cleared theme: unset reads as its built-in white
    // on black, as it did before any theme.
    colors.foreground = match defaults.0 {
        Some(foreground) => foreground,
        None => Rgb {
            r: 0xff,
            g: 0xff,
            b: 0xff,
        },
    };
    colors.background = match defaults.1 {
        Some(background) => background,
        None => Rgb { r: 0, g: 0, b: 0 },
    };
}

fn fringe_row(bar: libghostty_vt::terminal::Scrollbar) -> Option<u32> {
    let below = bar.offset.saturating_add(bar.len);
    (below < bar.total)
        .then(|| u32::try_from(below).ok())
        .flatten()
}

/// Frames a presentation published and has since replaced, kept until every
/// consumer lets go so a later projection refills their buffers instead of
/// allocating. A painter holds the frame it painted until it paints the next
/// one, which is after the publication that replaces it, so the buffer
/// usually comes back one projection later.
#[derive(Default)]
pub(crate) struct RetiredFrames(Vec<Arc<GridFrame>>);

impl RetiredFrames {
    /// Frames kept at once. The oldest goes when a newer one arrives, and
    /// its buffer is freed by whichever consumer drops it last.
    const LIMIT: usize = 2;

    pub(crate) fn retire(&mut self, frame: Arc<GridFrame>) {
        if self.0.len() == Self::LIMIT {
            self.0.remove(0);
        }
        self.0.push(frame);
    }

    /// The buffer of a retired frame no consumer holds any more. The
    /// publication table keeps no weak references, so a count of one is this
    /// list's own.
    pub(crate) fn reuse(&mut self) -> Option<GridBuffer> {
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
    pub(crate) fn discard_unheld(&mut self) {
        self.0.retain(|frame| Arc::strong_count(frame) > 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publication::Cursor;
    use crate::publication::GridDamage;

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

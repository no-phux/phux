//! What a block shows, as frames to paint.
//!
//! [`Shown`](phux_client_core::shown::Shown) fills an engine from a view over
//! protocol 2. [`Frames`] makes of it the same [`GridFrame`] that a 1.x
//! terminal publishes, so one painter draws both.

use std::sync::Arc;

use phux_client_core::shown::Picture;
use phux_protocol::ResourceId;

use crate::engine::EngineError;
use crate::projection::{Projection, RetiredFrames};
use crate::publication::GridFrame;

/// What draws one block, and remembers what it drew last.
pub struct Frames {
    id: ResourceId,
    projection: Projection,
    last: Option<Arc<GridFrame>>,
    retired: RetiredFrames,
}

impl std::fmt::Debug for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shows = f.debug_struct("Frames");
        shows.field("id", &self.id).finish_non_exhaustive()
    }
}

impl Frames {
    /// Frames that all have this id. It only tells them from those of other
    /// blocks here, so a painter can keep what it has.
    ///
    /// # Errors
    ///
    /// The engine can't be made.
    pub fn new(id: ResourceId) -> Result<Self, EngineError> {
        Ok(Self {
            id,
            projection: Projection::new()?,
            last: None,
            retired: RetiredFrames::default(),
        })
    }

    /// The picture as it is now. Not to be called for a frame nobody paints:
    /// what was written since the last one is drawn at once.
    ///
    /// # Errors
    ///
    /// The engine can't be read. The next frame is a whole one.
    pub fn draw(&mut self, picture: &Picture) -> Result<Arc<GridFrame>, EngineError> {
        let buffer = self.retired.reuse().unwrap_or_default();
        let (id, number) = (&self.id, picture.number());
        let projected = self
            .projection
            .project(id, picture.terminal(), number, buffer);
        let mut frame = projected.inspect_err(|_| self.last = None)?;
        frame.generation = self.last.as_ref().map_or(1, |last| last.generation + 1);
        frame.stream_id = u64::try_from(number).unwrap_or(u64::MAX);
        let frame = Arc::new(frame);
        if let Some(last) = self.last.replace(Arc::clone(&frame)) {
            self.retired.retire(last);
        }
        Ok(frame)
    }
}

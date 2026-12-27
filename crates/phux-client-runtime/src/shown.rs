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
        let terminal = picture.terminal();
        let mut frame = self.projection.project(id, terminal, number, buffer)?;
        frame.generation = self.last.as_ref().map_or(1, |last| last.generation + 1);
        frame.scrolled = picture.scrolled();
        frame.stream_id = u64::try_from(number).unwrap_or(u64::MAX);
        let frame = Arc::new(frame);
        if let Some(last) = self.last.replace(Arc::clone(&frame)) {
            self.retired.retire(last);
        }
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use phux_client_core::grid::GridDamage;
    use phux_client_core::shown::{Fit, Heard, Of, Put, Shown};
    use phux_protocol::ids::StreamId;
    use phux_protocol::input::InputEvent;
    use phux_protocol::input::focus::FocusEvent;
    use phux_protocol::v2::server::{
        CutBegin, CutChunk, CutReady, Failed, Output, ToClient, ViewOpened,
    };
    use phux_protocol::v2::terminal::{EVENT, VT};
    use phux_protocol::v2::{
        BlockKey, BlockRef, Data, DeliveryKind, HostKey, RunId, Size, SizeUnit,
    };
    use phux_protocol::wire::frame::ErrorCode;

    use super::{Frames, ResourceId};

    type Tested = Result<(), Box<dyn std::error::Error>>;

    fn on() -> Result<StreamId, &'static str> {
        StreamId::new(7).ok_or("it is 0")
    }

    fn size() -> Size {
        Size {
            width: 10,
            height: 3,
            unit: SizeUnit::Cells.into(),
            cell: None,
        }
    }

    fn block() -> BlockRef {
        BlockRef {
            host: HostKey::from_bytes([1; 16]),
            block: BlockKey::from_bytes([2; 16]),
        }
    }

    fn opened(request_id: u32, run: u64) -> Result<ToClient, &'static str> {
        Ok(ToClient::ViewOpened(ViewOpened {
            request_id,
            stream: on()?,
            delivery: DeliveryKind::Stream,
            format: VT.to_owned(),
            run: RunId(run),
            input: vec![EVENT.to_owned()],
            log: None,
        }))
    }

    /// A whole picture.
    fn picture(bytes: &'static [u8]) -> Result<[ToClient; 3], &'static str> {
        let (stream, cut) = (on()?, 1);
        Ok([
            ToClient::CutBegin(CutBegin {
                stream,
                cut,
                after: 0,
                size: None,
                format: VT.into(),
                leaves_out: None,
            }),
            ToClient::CutChunk(CutChunk {
                stream,
                cut,
                index: 0,
                bytes: Data(bytes.into()),
            }),
            ToClient::CutReady(CutReady { stream, cut }),
        ])
    }

    #[test]
    fn what_was_seen_and_typed_stays_while_nobody_looks() -> Tested {
        let mut shown = Shown::new(size());
        let mut frames = Frames::new(ResourceId::local(1))?;
        let key = || InputEvent::Focus(FocusEvent::Gained);
        assert_eq!(shown.put(key()), Put::Nowhere);
        assert_eq!(shown.fit(&size(), Of::default()), Fit::Open);
        shown.open(1, block());
        assert_eq!(shown.put(key()), Put::Waits);
        // The connection goes before the view is there.
        assert_eq!(shown.leave(), None);
        assert_eq!(shown.fit(&size(), Of::default()), Fit::Open);
        shown.open(2, block());
        assert_eq!(shown.hear(&opened(1, 1)?)?, Heard::Other);
        assert_eq!(shown.hear(&opened(2, 1)?)?, Heard::Opened);
        assert_eq!(shown.waiting(), [key()]);
        assert!(matches!(shown.put(key()), Put::Send(typed) if Ok(typed.stream) == on()));

        for part in picture(b"one\r\ntwo")? {
            shown.hear(&part)?;
        }
        let first = frames.draw(shown.seen().ok_or("nothing")?)?;
        assert_eq!((first.cols, first.rows), (10, 3));
        assert_eq!(first.damage, GridDamage::Full);
        let output = ToClient::Output(Output {
            stream: on()?,
            cut: 1,
            seq: 1,
            bytes: Data(b"!".as_slice().into()),
        });
        assert_eq!(shown.hear(&output)?, Heard::Draw);
        let next = frames.draw(shown.seen().ok_or("nothing")?)?;
        assert!(next.generation > first.generation);
        assert_eq!(next.dirty_rows().collect::<Vec<_>>(), [1]);

        assert_eq!(shown.leave().map(|close| close.stream), Some(on()?));
        assert!(shown.seen().is_some());
        assert_eq!(shown.hear(&output)?, Heard::Other);
        assert_eq!(shown.fit(&size(), Of::default()), Fit::Open);
        Ok(())
    }

    #[test]
    fn what_was_typed_goes_into_no_other_program() -> Tested {
        let mut shown = Shown::new(size());
        let key = || InputEvent::Focus(FocusEvent::Gained);
        let of = |run| Of {
            run: Some(phux_core::block::RunId(run)),
            starts: false,
        };
        shown.fit(&size(), of(1));
        shown.open(1, block());
        assert_eq!(shown.put(key()), Put::Waits);
        shown.leave();
        shown.fit(&size(), of(2));
        shown.open(2, block());
        assert_eq!(shown.hear(&opened(2, 2)?)?, Heard::Opened);
        assert!(shown.waiting().is_empty());
        assert!(shown.lost().is_some());
        // What is typed now is for the one that is there.
        assert!(matches!(shown.put(key()), Put::Send(typed) if typed.run == RunId(2)));
        assert_eq!(shown.lost(), None);
        Ok(())
    }

    #[test]
    fn a_frame_says_how_far_the_person_scrolled() -> Tested {
        let mut shown = Shown::new(size());
        let mut frames = Frames::new(ResourceId::local(1))?;
        shown.fit(&size(), Of::default());
        shown.open(1, block());
        shown.hear(&opened(1, 1)?)?;
        let mut scrolled = |shown: &Shown| -> Result<i64, Box<dyn std::error::Error>> {
            Ok(frames.draw(shown.seen().ok_or("nothing")?)?.scrolled)
        };
        for part in picture(b"1\r\n2\r\n3\r\n4\r\n5\r\n6")? {
            shown.hear(&part)?;
        }
        shown.scroll(-2);
        assert_eq!(scrolled(&shown)?, -2);
        // Another picture comes while they read in this one.
        for part in picture(b"3\r\n4\r\n5\r\n6\r\n7\r\n8")? {
            shown.hear(&part)?;
        }
        assert_eq!(scrolled(&shown)?, -2);
        assert!(shown.come_back());
        assert_eq!(scrolled(&shown)?, 0);
        Ok(())
    }

    #[test]
    fn a_block_that_is_no_terminal_says_why() -> Tested {
        let mut shown = Shown::new(size());
        shown.fit(&size(), Of::default());
        shown.open(1, block());
        let failed = ToClient::Failed(Failed {
            request_id: Some(1),
            code: ErrorCode::MalformedMessage,
            message: "It has no such format.".to_owned(),
            refusal: None,
            outcome: None,
            operation: None,
        });
        assert_eq!(shown.hear(&failed)?, Heard::Draw);
        assert_eq!(shown.why(), Some("It has no such format."));
        assert!(shown.seen().is_none());
        // It is not asked for again and again.
        assert_eq!(shown.fit(&size(), Of::default()), Fit::Fits);
        Ok(())
    }
}

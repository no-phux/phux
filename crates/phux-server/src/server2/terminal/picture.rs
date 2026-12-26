//! Pictures of a terminal, with as much of its history as fits.

use phux_protocol::caps::ImageProtocolSet;
use phux_protocol::v2::terminal::USUAL_HISTORY;
use phux_resource::creator::{Cut, Size, SizeUnit};
use phux_terminal_api::actor::{SnapshotRequest, TerminalHandle};
use tokio::sync::oneshot;

use super::{VT, named};

/// A picture has a multiple of this many lines of history, so that few are
/// tried until one fits.
const HISTORY_STEP: u32 = 1000;

/// Most lines of history in any picture.
const MOST_HISTORY: u32 = 128 * HISTORY_STEP;

/// How often the most that fits is looked for once something does.
const CLOSER: u32 = 3;

/// Most bytes in a picture.
const PICTURE_BYTES: usize = 8 * 1024 * 1024;

/// What an ended program leaves to look at.
#[derive(Debug)]
pub(super) struct Ended {
    usual: Cut,
    /// With all the history that fits, when the usual one leaves some out.
    whole: Option<Cut>,
}

impl Ended {
    pub(super) async fn of(terminal: &TerminalHandle) -> Option<Self> {
        let usual = draw(terminal, USUAL_HISTORY).await?;
        let whole = if usual.leaves_out {
            draw(terminal, 0).await
        } else {
            None
        };
        Some(Self { usual, whole })
    }

    /// The one that has so many lines of history, 0 for all.
    pub(super) fn with(&self, lines: u32) -> Cut {
        let is_usual = (1..=USUAL_HISTORY).contains(&lines);
        let whole = self.whole.as_ref().filter(|_| !is_usual);
        whole.unwrap_or(&self.usual).clone()
    }
}

/// What a terminal looks like now with so many lines of history, 0
/// for all, or with as many as fit. Images go only when no history is left to
/// leave out.
pub(super) async fn draw(terminal: &TerminalHandle, lines: u32) -> Option<Cut> {
    let steps = match lines {
        0 => MOST_HISTORY,
        lines => lines.clamp(USUAL_HISTORY, MOST_HISTORY),
    }
    .div_ceil(HISTORY_STEP);
    if let Some(drawn) = draw_most(terminal, steps, ImageProtocolSet::all()).await {
        return Some(drawn);
    }
    let drawn = draw_most(terminal, steps, ImageProtocolSet::new()).await;
    if drawn.is_some() {
        tracing::warn!(
            "the images of a terminal are too large for a picture of it and are left out"
        );
    }
    drawn
}

/// What it looks like with these images and at most so many steps of history.
async fn draw_most(terminal: &TerminalHandle, steps: u32, images: ImageProtocolSet) -> Option<Cut> {
    let (mut fits, mut not) = (steps, steps + 1);
    let mut bare = None;
    let mut best = loop {
        if fits == 0 {
            return bare;
        }
        if let Some(drawn) = draw_with(terminal, Some(fits * HISTORY_STEP), images).await {
            break drawn;
        }
        if bare.is_none() {
            // Less history is no help where the screen alone does not fit.
            bare = Some(draw_with(terminal, None, images).await?);
        }
        not = fits;
        fits /= 2;
    };
    for _ in 0..CLOSER {
        let middle = fits.midpoint(not);
        if middle == fits {
            break;
        }
        match draw_with(terminal, Some(middle * HISTORY_STEP), images).await {
            Some(drawn) => (best, fits) = (drawn, middle),
            None => not = middle,
        }
    }
    Some(best)
}

/// What it looks like with exactly so many lines of history, if that fits.
async fn draw_with(
    terminal: &TerminalHandle,
    lines: Option<u32>,
    images: ImageProtocolSet,
) -> Option<Cut> {
    let (reply, answer) = oneshot::channel();
    let asked = SnapshotRequest {
        scrollback: lines,
        image_protocols: images,
        max_bytes: PICTURE_BYTES,
        max_frames: usize::MAX,
        chunk_bytes: PICTURE_BYTES,
        reply,
    };
    terminal.snapshot.send(asked).await.ok()?;
    let (drawn, after) = match answer.await.ok()? {
        Ok(drawn) => drawn,
        Err(why) => {
            tracing::debug!(%why, ?lines, "a terminal can't be drawn so");
            return None;
        }
    };
    let mut body = drawn.scrollback;
    body.extend_from_slice(&drawn.bytes);
    Some(Cut {
        format: named(VT),
        size: Some(Size {
            width: drawn.cols.into(),
            height: drawn.rows.into(),
            unit: SizeUnit::Cells,
            cell: None,
        }),
        after,
        leaves_out: drawn.leaves_out,
        body: body.into(),
    })
}

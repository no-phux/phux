//! The row under a scrolled-back viewport, which the replica projects with
//! it, drawn as the grid's last row so trackpad scrolling can show part of
//! a row more than the viewport holds (`Desk::glide`). It is named by what
//! it shows, as every row is: crossing a row's edge, the viewport's last
//! row becomes the fringe (or the fringe its last row) as the same
//! element, where it was, rather than one going as a copy comes.

use std::collections::HashMap;

use phux_client_runtime::draw::{DrawList, Theme, Visibility};
use phux_client_runtime::publication::GridFrame;
use rune::{Color, El, memo};

use super::{Metrics, row_el, split};

/// `frame`'s fringe row, numbered after the rows in `seen`. `None` when
/// the frame has none: it follows the live tail, where nothing is below.
pub(super) fn row(
    frame: &GridFrame,
    theme: &Theme<Color>,
    visibility: Visibility,
    metrics: &Metrics,
    seen: &mut HashMap<u64, u16>,
) -> Option<El> {
    let below = frame.fringe()?;
    let list = DrawList::build(&below, theme, visibility);
    let rows = split(&list);
    let row = rows.first()?;
    let version = row.version(&list, metrics);
    let twin = seen.entry(version).or_default();
    let id = format!("r{version:x}-{twin}");
    *twin += 1;
    Some(memo(id, version, || row_el(&list, row, metrics)))
}

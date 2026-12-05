//! The row under a scrolled-back viewport, which the replica projects with
//! it, drawn below the last row so trackpad scrolling can show part of a
//! row more than the viewport holds (`Desk::glide`).

use phux_client_runtime::draw::{DrawList, Visibility};
use phux_client_runtime::publication::GridFrame;
use rune::{El, el, memo};

use super::{Bold, Metrics, row_el, split, theme};
use crate::theme::Selection;

/// `frame`'s fringe row, placed just under its last row. `None` when the
/// frame has none: it follows the live tail, where nothing is below.
pub(crate) fn fringe(
    frame: &GridFrame,
    metrics: &Metrics,
    selection: Selection,
    bold: Bold,
) -> Option<El> {
    if frame.buffer.fringe.is_empty() {
        return None;
    }
    let version = (
        std::ptr::from_ref(frame) as usize,
        (frame.generation, frame.last_seq),
        (metrics.font_size.to_bits(), metrics.cell_w.to_bits()),
        selection.key(),
        bold,
    );
    let row = memo(format!("fringe-{}", frame.terminal_id), version, || {
        let Some(below) = frame.fringe() else {
            return el();
        };
        let list = DrawList::build(&below, &theme(selection, bold), Visibility::default());
        let rows = split(&list);
        let ground = list.background;
        rows.first()
            .map_or_else(el, |row| row_el(&list, row, metrics).fill(ground))
    });
    let width = f32::from(frame.cols) * metrics.cell_w;
    let top = f32::from(frame.rows) * metrics.cell_h;
    // It comes, goes and changes with the scroll at once, as the grid's
    // rows do.
    let row = el().absolute(0.0, top).w(width).child(row);
    Some(row.instant_changes().transition(rune::Transition::none()))
}

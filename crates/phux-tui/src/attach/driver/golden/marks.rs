//! What the live client writes over a composed frame, for which no cells
//! exist: copy mode's marks and row, and pane numbers. The bytes go through a
//! terminal of the screen's size, and the cells they reach are taken back.

use super::*;
use crate::attach::driver::overlay_paint::paint_copy_mode_status;
use crate::attach::pane_state::published_replica;
use crate::render::overlay::pane_picks::paint_numbers;
use crate::render::overlay::selection::{CopyMarks, SelectionRect};

/// Row 0 of the focused pane from its second to its fifth column.
const SELECTED: SelectionRect = SelectionRect {
    start_row: 0,
    start_col: 1,
    end_row: 0,
    end_col: 4,
    rectangle: false,
};

/// `bytes` as a terminal of `size` shows them.
pub(super) fn replay(bytes: &[u8], size: (u16, u16)) -> Outcome<RenderedFrame> {
    let id = ResourceId::local(99);
    let (kernel, _, mut panes) = published_test_state(&[(&id, size.0, size.1, bytes)]);
    let mut out = RenderedFrame::blank(size.0, size.1);
    let walk = published_replica(&kernel, &id).ok_or("no replica")?;
    let slot = panes.get_mut(&id).ok_or("no slot")?;
    slot.renderer
        .render_at_cells(walk, &mut out, (0, 0), size)?;
    Ok(out)
}

/// Moves `rect` over. A wide character the rect cuts in half goes, as on a
/// terminal.
fn take(frame: &mut RenderedFrame, from: &RenderedFrame, rect: crate::layout::Rect) {
    for y in rect.y..rect.y + rect.h {
        let cut = frame
            .cell(y, rect.x)
            .is_some_and(|cell| cell.grapheme.is_empty());
        if cut && let Some(head) = frame.cell_mut(y, rect.x - 1) {
            " ".clone_into(&mut head.grapheme);
        }
        for x in rect.x..rect.x + rect.w {
            if let (Some(to), Some(cell)) = (frame.cell_mut(y, x), from.cell(y, x)) {
                *to = cell.clone();
            }
        }
    }
}

/// Copy mode on `id`, which hides the terminal's own cursor.
pub(super) fn copy(
    frame: &mut RenderedFrame,
    kernel: &crate::attach::pane_state::AttachKernel,
    slot: &mut PaneSlot,
    (id, rect, content): (&ResourceId, crate::layout::Rect, crate::layout::Rect),
    theme: &Theme,
) -> Outcome<()> {
    let size = (frame.cols, frame.rows);
    let mut bytes = Vec::new();
    slot.renderer.set_copy_marks(CopyMarks {
        selection: Some(SELECTED),
        ..CopyMarks::default()
    });
    let walk = published_replica(kernel, id).ok_or("no replica")?;
    slot.renderer
        .render_at_full(walk, &mut bytes, (rect.x, rect.y), (rect.w, rect.h))?;
    paint_copy_mode_status(&mut bytes, SELECTED, None, content, size, theme)?;
    let shown = replay(&bytes, size)?;
    // Only the attribute copy mode adds.
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            if let (Some(to), Some(cell)) = (frame.cell_mut(y, x), shown.cell(y, x)) {
                to.style.inverse = cell.style.inverse;
            }
        }
    }
    let row = crate::layout::Rect {
        y: size.1 - 1,
        h: 1,
        ..content
    };
    take(frame, &shown, row);
    frame.cursor = None;
    Ok(())
}

pub(super) fn numbers(
    frame: &mut RenderedFrame,
    rects: &[crate::layout::Rect],
    theme: &Theme,
) -> Outcome<()> {
    let mut bytes = Vec::new();
    let spots = (1..).zip(rects).map(|(n, r)| (n, *r, n == 2));
    paint_numbers(&mut bytes, spots, theme)?;
    let shown = replay(&bytes, (frame.cols, frame.rows))?;
    for r in rects {
        let (w, h) = if r.w >= 5 && r.h >= 3 { (5, 3) } else { (1, 1) };
        let spot = crate::layout::Rect {
            x: r.x + (r.w - w) / 2,
            y: r.y + (r.h - h) / 2,
            w,
            h,
        };
        take(frame, &shown, spot);
    }
    Ok(())
}

/// The box of a `popup` whose command failed, with what it printed.
pub(super) fn popup(
    frame: &mut RenderedFrame,
    content: crate::layout::Rect,
    theme: &Theme,
) -> Outcome<()> {
    let place = crate::attach::floating::floating_box(content);
    let mark = ExitMark {
        status: Some(2),
        signal: None,
    };
    let title = format!("make test · {} · any key", mark.label());
    let mut bytes = Vec::new();
    crate::attach::floating::paint_floating_frame(&mut bytes, place, &title, theme)?;
    let id = ResourceId::local(99);
    let printed: &[u8] = b"\x1b[31mmake\x1b[0m: *** [all] Error 2";
    let inner = place.inner;
    let (kernel, _, mut panes) = published_test_state(&[(&id, inner.w, inner.h, printed)]);
    let walk = published_replica(&kernel, &id).ok_or("no replica")?;
    panes
        .get_mut(&id)
        .ok_or("no slot")?
        .renderer
        .render_at_full(walk, &mut bytes, (inner.x, inner.y), (inner.w, inner.h))?;
    let shown = replay(&bytes, (frame.cols, frame.rows))?;
    take(frame, &shown, place.outer);
    frame.cursor = None;
    Ok(())
}

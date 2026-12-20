//! While another client's view keeps a desktop pane smaller than its slot,
//! name that client in the letterbox margin and offer to lock the view size
//! (`phux.sized-by/v1`).

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::{El, col, el, row, text};
use rune_kit::ButtonVariant;

use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, Room, Size, icons, keep_from_pane, pane_chip};

/// Where the letterbox note sits inside `host` relative to the terminal grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Band {
    /// Centred in the empty strip below the grid.
    Bottom,
    /// Centred in the empty strip to the right of the grid.
    Right { stacked: bool },
    /// The margin is thinner than a control: pin cleanly along the bottom-left
    /// edge so it stays clear of the bottom-right history pill and host tag.
    Corner,
}

/// The letterbox note for `id`, or `None` when the pane fills its slot,
/// belongs to this window, stands in as a held picture, or runs on a phone.
pub(super) fn note(
    desk: &Desk,
    id: &ResourceId,
    frame: &GridFrame,
    area: [f32; 2],
    held: bool,
    pad: f32,
    t: &Tokens,
) -> Option<El> {
    if held || desk.phone.is_some() || area[0] <= 0.0 || area[1] <= 0.0 {
        return None;
    }
    let metrics = desk.metrics();
    let (fit_cols, fit_rows) = metrics.fit(area);
    let under_cols = frame.cols < fit_cols;
    let under_rows = frame.rows < fit_rows;
    if !under_cols && !under_rows {
        return None;
    }
    let sizer = desk.sized_by(id)?;
    let grid_w = f32::from(frame.cols) * metrics.cell_w;
    let grid_h = f32::from(frame.rows) * metrics.cell_h;
    let margin_bottom = (area[1] - grid_h).max(0.0);
    let margin_right = (area[0] - grid_w).max(0.0);
    let band = choose_band(under_rows, under_cols, margin_bottom, margin_right, t);
    let bar = bar(desk, id, sizer.summary(), band, area[0], margin_right, t);
    Some(place(bar, band, pad, grid_w, grid_h, t))
}

fn choose_band(
    under_rows: bool,
    under_cols: bool,
    margin_bottom: f32,
    margin_right: f32,
    t: &Tokens,
) -> Band {
    let min_bottom = t.space.s8;
    let min_right_row = t.space.s16 * 4.0;
    let min_right_col = t.space.s16 * 2.0;
    if under_rows && margin_bottom >= min_bottom {
        Band::Bottom
    } else if under_cols && margin_right >= min_right_col {
        Band::Right {
            stacked: margin_right < min_right_row,
        }
    } else {
        Band::Corner
    }
}

fn bar(
    desk: &Desk,
    id: &ResourceId,
    summary: String,
    band: Band,
    area_w: f32,
    margin_right: f32,
    t: &Tokens,
) -> El {
    let label = text(summary)
        .key(format!("sized-by-text-{id}"))
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
        .truncate()
        .min_w(0.0)
        .shrink();
    let action = (!desk.connection.size_locked).then(|| {
        Button::new(
            format!("sized-by-lock-{id}"),
            "Lock view size",
            ButtonVariant::Ghost,
            Size::SMALL,
        )
        .icon(&icons::LOCK)
        .build(t)
        .on_press(|d: &mut Desk| d.set_size_lock(true))
    });
    let content = match band {
        Band::Right { stacked: true } => col()
            .gap(t.space.s1)
            .items_center()
            .child(label)
            .children(action),
        Band::Bottom | Band::Right { stacked: false } | Band::Corner => row()
            .gap(t.space.s2)
            .items_center()
            .child(label)
            .children(action),
    };
    let max_w = match band {
        Band::Right { .. } => (margin_right - t.space.s2).max(0.0),
        Band::Bottom | Band::Corner => (area_w - t.space.s2).max(0.0),
    };
    pane_chip(content, Room::Snug, None, t)
        .key(format!("sized-by-{id}"))
        .max_w(max_w)
        .cursor(rune::Cursor::Default)
        .on_drag(keep_from_pane)
}

fn place(bar: El, band: Band, pad: f32, grid_w: f32, grid_h: f32, t: &Tokens) -> El {
    match band {
        Band::Bottom => el()
            .pin(Some(pad), Some(pad + grid_h), Some(pad), Some(pad))
            .center()
            .child(bar),
        Band::Right { .. } => el()
            .pin(Some(pad + grid_w), Some(pad), Some(pad), Some(pad))
            .center()
            .child(bar),
        Band::Corner => bar.pin(Some(pad + t.space.s2), None, None, Some(pad + t.space.s2)),
    }
}

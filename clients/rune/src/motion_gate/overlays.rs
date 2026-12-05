//! What floats over the window: toasts, the confirm card, menus, the
//! title bar, the palette's results as they filter.

use rune::motion_gate::{AllowRow, Job};

pub(super) fn cells() -> Vec<(String, Job)> {
    Vec::new()
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

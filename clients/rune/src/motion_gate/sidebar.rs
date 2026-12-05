//! The sidebar: rows arriving and leaving, agents changing state, a row
//! picked, a group folding, a row dragged.

use rune::motion_gate::{AllowRow, Job};

pub(super) fn cells() -> Vec<(String, Job)> {
    Vec::new()
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

//! The tab row: tabs opening, closing and arriving, the row itself
//! appearing with a second tab.

use rune::motion_gate::{AllowRow, Job};

pub(super) fn cells() -> Vec<(String, Job)> {
    Vec::new()
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

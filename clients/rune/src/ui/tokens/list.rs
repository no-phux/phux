//! A list's rhythm at the window's density: how tall a row stands, how
//! far its content sits from its edges, and the gap between rows.
//! `[sidebar.views] density` sets it; lists read it here instead of
//! picking spacing for themselves.

use phux_config_core::views::Density;
use phux_design::tokens::SPACE;

/// Row and gap sizes for a list, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct List {
    /// The least a row stands, whatever its lines take.
    pub(crate) row_h: f32,
    /// A row's padding above and below its content.
    pub(crate) row_py: f32,
    /// The space between two rows.
    pub(crate) gap: f32,
}

impl List {
    /// The rhythm at `density`. Comfortable rows hold a name and a detail
    /// line; compact rows hold one line at the house row height, flush.
    pub(crate) const fn at(density: Density) -> Self {
        match density {
            Density::Comfortable => Self {
                row_h: SPACE.s8,
                row_py: SPACE.s0_5,
                gap: SPACE.s0_5,
            },
            Density::Compact => Self {
                row_h: SPACE.row_h,
                row_py: SPACE.s0,
                gap: SPACE.s0,
            },
        }
    }
}

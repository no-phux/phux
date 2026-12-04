//! The chrome's rhythm at the window's density: how tall a list row
//! stands, how far its content sits from its edges, the gap between rows,
//! and how tall a pane's title row is. The values are the design tokens'
//! density variants (`tokens/src/variants/density.json`); Settings'
//! Density and `[sidebar.views] density` pick one, and views read it here
//! instead of picking spacing for themselves.

use phux_config_core::views::Density;
use phux_design::tokens::{DENSITY, Density as Variant};

/// Row and gap sizes for a list, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct List {
    /// The least a row stands, whatever its lines take.
    pub(crate) row_h: f32,
    /// A row's padding above and below its content.
    pub(crate) row_py: f32,
    /// The space between two rows.
    pub(crate) gap: f32,
    /// A pane's title row, over its terminal in a split.
    pub(crate) pane_header_h: f32,
}

/// The design tokens' variant for `density`.
const fn variant(density: Density) -> Variant {
    match density {
        Density::Comfortable => DENSITY.comfortable,
        Density::Compact => DENSITY.compact,
    }
}

impl List {
    /// The rhythm at `density`. Comfortable rows hold a name and a detail
    /// line; compact rows hold one line at the house row height, flush.
    pub(crate) const fn at(density: Density) -> Self {
        let v = variant(density);
        Self {
            row_h: v.list.row_h,
            row_py: v.list.row_py,
            gap: v.list.gap,
            pane_header_h: v.pane_header_h,
        }
    }
}

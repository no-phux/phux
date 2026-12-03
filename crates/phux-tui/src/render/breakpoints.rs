//! The responsive-chrome breakpoints (`docs/status-bar.md#breakpoints`),
//! built per attach so the bar, sidebar, and overlays agree on "compact".

use phux_config::ChromeCfg;

/// Column and row thresholds the whole chrome shares. [`Default`] is the
/// shipped values, for sites with no config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChromeBreakpoints {
    /// Width at or below which the chrome is column-starved. 64: a 60% box
    /// there leaves 34 columns of picker text, under a legible
    /// `session/window` plus branch.
    pub(crate) compact_cols: u16,

    /// Height at or below which the chrome is row-starved. 18: a 60% box
    /// there keeps four list rows after the shared modal chrome.
    pub(crate) compact_rows: u16,

    /// The narrowest pane area worth tiling into (40, half a classic
    /// terminal); no sidebar is reserved below `sidebar width + this`.
    pub(crate) min_pane_cols: u16,
}

impl ChromeBreakpoints {
    /// The shipped thresholds as a `const` (a test pins them to `[chrome]`'s
    /// serde defaults).
    pub(crate) const DEFAULT: Self = Self {
        compact_cols: 64,
        compact_rows: 18,
        min_pane_cols: 40,
    };

    /// Snapshot `[chrome]`; absent fields take their serde defaults.
    #[must_use]
    pub(crate) const fn from_cfg(cfg: &ChromeCfg) -> Self {
        Self {
            compact_cols: cfg.compact_cols,
            compact_rows: cfg.compact_rows,
            min_pane_cols: cfg.min_pane_cols,
        }
    }

    /// Whether a viewport `cols` wide is column-starved.
    #[must_use]
    pub(crate) const fn is_col_starved(self, cols: u16) -> bool {
        cols <= self.compact_cols
    }

    /// Whether a viewport `rows` tall is row-starved.
    #[must_use]
    pub(crate) const fn is_row_starved(self, rows: u16) -> bool {
        rows <= self.compact_rows
    }
}

impl Default for ChromeBreakpoints {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::ChromeBreakpoints;
    use phux_config::ChromeCfg;

    /// The serde defaults and [`ChromeBreakpoints::default`] name the same
    /// numbers.
    #[test]
    fn the_defaults_match_the_config_defaults() {
        assert_eq!(
            ChromeBreakpoints::default(),
            ChromeBreakpoints::from_cfg(&ChromeCfg::default())
        );
    }

    /// The thresholds are inclusive: a viewport *at* the breakpoint is
    /// already starved, matching `outer.width <= COMPACT_COLS`.
    #[test]
    fn the_thresholds_are_inclusive() {
        let bp = ChromeBreakpoints::default();
        assert!(bp.is_col_starved(64));
        assert!(!bp.is_col_starved(65));
        assert!(bp.is_row_starved(18));
        assert!(!bp.is_row_starved(19));
    }
}

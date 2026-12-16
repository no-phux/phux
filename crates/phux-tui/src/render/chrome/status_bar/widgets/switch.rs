//! `switch` widget — a clickable chip that opens the fleet switcher: the
//! visible signpost for `prefix A` on terminals too narrow for the sidebar.

use std::collections::BTreeMap;

pub use phux_config::widget::kinds::switch::SwitchOpts as SwitchWidget;
use phux_config::widget::kinds::switch::parse;

use super::{CellHit, StatusWidget, WidgetCells, WidgetContext, WidgetError};

impl StatusWidget for SwitchWidget {
    /// The padded label, every cell (padding included) a click target.
    fn render(&self, _ctx: &WidgetContext<'_>) -> WidgetCells {
        WidgetCells::chip(&self.label, &self.chip, CellHit::Switch)
    }

    /// Whole or not at all: a clipped chip is a smaller target claiming the
    /// same columns.
    fn render_within(&self, ctx: &WidgetContext<'_>, budget: usize) -> WidgetCells {
        self.render(ctx).whole_within(budget)
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    Ok(Box::new(parse(opts)?))
}

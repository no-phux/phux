//! `text` widget — a literal string, for separators, labels, and decoration.

use std::collections::BTreeMap;

pub use phux_config::widget::kinds::text::TextOpts as TextWidget;
use phux_config::widget::kinds::text::parse;

use super::{StatusWidget, WidgetCells, WidgetContext, WidgetError};

impl StatusWidget for TextWidget {
    fn render(&self, _ctx: &WidgetContext<'_>) -> WidgetCells {
        WidgetCells::from_text(&self.value)
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    Ok(Box::new(parse(opts)?))
}

//! `time` widget — strftime-formatted wall clock.

use std::collections::BTreeMap;
use std::time::Duration;

pub use phux_config::widget::kinds::time::TimeOpts as TimeWidget;
use phux_config::widget::kinds::time::parse;

use super::{StatusWidget, WidgetCells, WidgetContext, WidgetError};

impl StatusWidget for TimeWidget {
    fn render(&self, ctx: &WidgetContext<'_>) -> WidgetCells {
        let text = jiff::Zoned::try_from(ctx.now)
            .and_then(|now| jiff::fmt::strtime::format(&self.format, &now))
            .unwrap_or_default();
        WidgetCells::from_text(&text)
    }

    /// Whole or not at all: a clipped clock (`Wed 18:…`) tells no time.
    fn render_within(&self, ctx: &WidgetContext<'_>, budget: usize) -> WidgetCells {
        self.render(ctx).whole_within(budget)
    }

    fn poll_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    Ok(Box::new(parse(opts)?))
}

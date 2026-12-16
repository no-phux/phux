//! `exit` widget — the focused pane's last command exit code (OSC 133 `D`).
//! Renders nothing until a code is known.

use std::collections::BTreeMap;

pub use phux_config::widget::kinds::exit_status::ExitOpts as ExitWidget;
use phux_config::widget::kinds::exit_status::parse;

use super::{StatusWidget, WidgetCells, WidgetContext, WidgetError};

impl StatusWidget for ExitWidget {
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "`{code}` is this widget's TOML placeholder"
    )]
    fn render(&self, ctx: &WidgetContext<'_>) -> WidgetCells {
        ctx.last_exit.map_or_else(
            || WidgetCells { cells: Vec::new() },
            |code| WidgetCells::from_text(&self.format.replace("{code}", &code.to_string())),
        )
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    Ok(Box::new(parse(opts)?))
}

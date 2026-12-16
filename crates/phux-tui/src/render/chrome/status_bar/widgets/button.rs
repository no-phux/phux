//! `button` widget — a clickable label that runs one TUI action: the `+`
//! after the tab strip, a `+ session` chip, or any argument-free action a
//! user wants one click away.

use std::collections::BTreeMap;

pub use phux_config::widget::kinds::button::ButtonOpts as ButtonWidget;
use phux_config::widget::kinds::button::parse;

use super::{CellHit, StatusWidget, WidgetCells, WidgetContext, WidgetError};

impl StatusWidget for ButtonWidget {
    fn render(&self, _ctx: &WidgetContext<'_>) -> WidgetCells {
        WidgetCells::chip(&self.label, &self.style, CellHit::Action(self.action))
    }

    /// Whole or not at all: a clipped button is a smaller target claiming
    /// the same columns.
    fn render_within(&self, ctx: &WidgetContext<'_>, budget: usize) -> WidgetCells {
        self.render(ctx).whole_within(budget)
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    Ok(Box::new(parse(opts)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> WidgetContext<'static> {
        WidgetContext::new(std::time::SystemTime::UNIX_EPOCH, "", "", &[])
    }

    /// Every padded cell is the action's click target.
    #[test]
    fn renders_a_padded_label_stamped_with_its_action() {
        let widget = ButtonWidget {
            action: "new-tab",
            label: "+".to_owned(),
            style: super::super::CellStyle::default(),
        };
        let cells = widget.render(&ctx()).cells;
        assert_eq!(cells.len(), 3);
        assert!(
            cells
                .iter()
                .all(|cell| cell.hit == Some(CellHit::Action("new-tab")))
        );
        assert!(widget.render_within(&ctx(), 2).cells.is_empty());
    }
}

//! `session-name` widget — the current session name, optionally prefixed,
//! truncated, and templated.

use std::collections::BTreeMap;

pub use phux_config::widget::kinds::session_name::SessionNameOpts as SessionNameWidget;
use phux_config::widget::kinds::session_name::parse;

use super::{StatusWidget, WidgetCells, WidgetContext, WidgetError};

impl StatusWidget for SessionNameWidget {
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "`{name}` is this widget's TOML placeholder"
    )]
    fn render(&self, ctx: &WidgetContext<'_>) -> WidgetCells {
        let name = ctx.session_name;
        let name = self
            .max_len
            .and_then(|n| name.char_indices().nth(n))
            .map_or(name, |(end, _)| &name[..end]);
        let prefix = self.prefix.as_deref().unwrap_or("");
        if prefix.is_empty() && self.format == "{name}" {
            return WidgetCells::from_text(name);
        }
        WidgetCells::from_text(&format!("{prefix}{}", self.format.replace("{name}", name)))
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    Ok(Box::new(parse(opts)?))
}

#[test]
fn session_name_truncates_before_formatting_and_clips_by_columns() {
    let ctx = WidgetContext::new(std::time::UNIX_EPOCH, "e\u{301}界x", "", &[]);
    let mut widget = SessionNameWidget {
        prefix: None,
        max_len: Some(3),
        format: "{name}".into(),
    };
    let strip = widget.render(&ctx);
    assert_eq!(strip, WidgetCells::from_text("e\u{301}界"));
    assert_eq!(strip.clipped(2), WidgetCells::from_text("e\u{301}…"));
    widget.prefix = Some("#".into());
    widget.format = "[{name}]".into();
    assert_eq!(widget.render(&ctx), WidgetCells::from_text("#[e\u{301}界]"));
}

//! Window-local catalog and bounded invocation diagnostics, including rejected
//! generations. Informational text is never interpreted as an action or markup.
use crate::desk::Desk;
use crate::ui::tokens::SheetWidth;
use crate::ui::{Paint, Sheet, Tokens};
use rune::{El, col, text};

pub(super) fn close(desk: &mut Desk) {
    desk.plugins.diagnostics_open = false;
}

pub(super) fn sheet(desk: &Desk, t: &Tokens) -> Option<El> {
    if !desk.plugins.diagnostics_open {
        return None;
    }
    let mut words = desk.plugins.actions.diagnostics();
    if let Some(d) = &desk.plugins.dialogue {
        for note in &d.failures {
            words.push_str(note);
            words.push('\n');
        }
    }
    if words.is_empty() {
        words = "No extension diagnostics recorded in this window.".into();
    }
    let generation = desk
        .plugins
        .actions
        .snapshot
        .as_ref()
        .map_or(0, |s| s.generation);
    let body = col()
        .key("extension-diagnostics")
        .w_full()
        .padding(t.space.sheet_pad)
        .gap(t.space.s2)
        .child(
            text(format!("Active catalog generation {generation}"))
                .font(t.ty.label)
                .color(t.roles.text.text.paint()),
        )
        .child(
            text(words)
                .font(t.ty.mono)
                .color(t.roles.text.dim.paint())
                .wrap_anywhere(),
        );
    Some(
        Sheet::new(
            "extension-diagnostics-sheet",
            "Extension Diagnostics",
            SheetWidth::Compact,
            close,
        )
        .build(desk, body, t),
    )
}

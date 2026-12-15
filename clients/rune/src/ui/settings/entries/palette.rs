//! Settings in the command palette: a row per setting with its value.

use super::{Desk, Row, SPECS};

/// A palette row for every setting this window has, its value beside it.
/// A switch or a value stepped in place changes from the palette; a
/// setting with more to choose (a menu, a stepper) opens Settings at it.
pub(crate) fn palette_items(desk: &Desk) -> Vec<crate::palette::Item> {
    let shown = SPECS.iter().filter(|spec| (spec.shown)(desk));
    shown
        .filter(|spec| !matches!(spec.row, Row::Link { opens: true, .. }))
        .map(|spec| {
            let value = spec.value(desk);
            let detail = match spec.row {
                _ if (spec.managed)(desk) => "Set in config.toml".to_owned(),
                Row::Switch { on, .. } if on(desk) => {
                    "On \u{2713} \u{b7} Return turns it off".to_owned()
                }
                Row::Switch { .. } => "Off \u{b7} Return turns it on".to_owned(),
                Row::Link { .. } => format!("{value} \u{b7} Return changes it"),
                Row::Choice(_) | Row::Own { .. } => format!("{value} \u{2026}"),
            };
            crate::palette::Item {
                title: spec.title.to_owned(),
                detail,
                kind: "setting",
                target: crate::palette::Target::Setting(spec.title),
            }
        })
        .collect()
}

/// Run the palette row of the setting titled `title`.
pub(crate) fn palette_run(desk: &mut Desk, title: &str) {
    let Some(spec) = SPECS.iter().find(|spec| spec.title == title) else {
        return;
    };
    match spec.row {
        Row::Switch { press, .. } | Row::Link { press, .. } if !(spec.managed)(desk) => {
            press(desk);
        }
        _ => {
            desk.settings_ui.query = rune::TextEdit::new(spec.title);
            desk.settings_ui.category = Some(spec.category);
            if !desk.settings_open {
                desk.toggle_settings();
            }
            desk.focus_settings_search();
        }
    }
}

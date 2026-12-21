//! Settings in the command palette: a row per setting with its value.

use super::{Desk, Row, Spec};

fn specs() -> impl Iterator<Item = &'static Spec> {
    super::grouped_specs().map(|(spec, _)| spec)
}

/// A palette row, its value beside it, for each setting this window has
/// whose title or keywords start a word with every word of `query`: a
/// setting is found by name, never by scattered letters, and an empty
/// palette lists none. A switch or a value stepped in place changes from
/// the palette; a setting with more to choose (a menu, a stepper) opens
/// Settings at it.
pub(crate) fn palette_items(desk: &Desk, query: &str) -> Vec<crate::palette::Item> {
    let typed: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let named = |spec: &&Spec| {
        let words = format!("{} {}", spec.title, spec.aliases).to_lowercase();
        let words = words.split(|c: char| !c.is_alphanumeric());
        !typed.is_empty()
            && (typed.iter()).all(|word| words.clone().any(|w| w.starts_with(word.as_str())))
    };
    let shown = specs().filter(|spec| (spec.shown)(desk));
    shown
        .filter(|spec| !matches!(spec.row, Row::Link { opens: true, .. }))
        .filter(named)
        .map(|spec| {
            let value = spec.value(desk);
            let detail = match spec.row {
                _ if (spec.managed)(desk) => "Set in config.toml".to_owned(),
                Row::Switch { on, .. } if on(desk) => {
                    "On \u{2713} \u{b7} Return turns it off".to_owned()
                }
                Row::Switch { .. } => "Off \u{b7} Return turns it on".to_owned(),
                Row::Link { .. } => format!("{value} \u{b7} Return changes it"),
                Row::Choice(_) | Row::Own { .. } if value.is_empty() => "\u{2026}".to_owned(),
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

/// The keywords of the setting titled `title`, for the palette's ranking.
pub(crate) fn palette_aliases(title: &str) -> &'static [&'static str] {
    specs()
        .find(|spec| spec.title == title)
        .map_or(&[], |spec| std::slice::from_ref(&spec.aliases))
}

/// Run the palette row of the setting titled `title`.
pub(crate) fn palette_run(desk: &mut Desk, title: &str) {
    let Some(spec) = specs().find(|spec| spec.title == title) else {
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

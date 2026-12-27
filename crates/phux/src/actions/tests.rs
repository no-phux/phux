use std::collections::BTreeSet;

use super::{ACTIONS, Palette};

/// [`ACTIONS`] declares every `ACTION_NAMES` entry exactly once and
/// nothing else, so config validation and dispatch agree.
#[test]
fn the_registry_declares_every_action_name_exactly_once() {
    let names: BTreeSet<&str> = phux_config::vocab::ACTION_NAMES.iter().copied().collect();
    assert_eq!(
        names.len(),
        phux_config::vocab::ACTION_NAMES.len(),
        "ACTION_NAMES repeats a name",
    );
    let mut declared = BTreeSet::new();
    for spec in ACTIONS {
        assert!(
            declared.insert(spec.name),
            "`{}` is declared twice",
            spec.name
        );
        assert!(
            names.contains(spec.name),
            "`{}` is declared but missing from phux_config::vocab::ACTION_NAMES, \
             so config validation would reject a binding to it",
            spec.name,
        );
    }
    for name in &names {
        assert!(
            declared.contains(name),
            "`{name}` is in ACTION_NAMES but has no ActionSpec in ACTIONS",
        );
    }
}

/// Every row documents itself, and a hidden one says why.
#[test]
fn every_action_is_documented() {
    for spec in ACTIONS {
        assert!(
            !spec.description.trim().is_empty(),
            "`{}` has an empty description",
            spec.name
        );
        if let Palette::Hidden { reason } = spec.palette {
            assert!(
                !reason.trim().is_empty(),
                "`{}` has an empty reason",
                spec.name
            );
        }
    }
}

/// Every row's description, parameters, palette title and hidden reason say
/// tab and pane: the generated actions reference renders from them.
#[test]
fn registry_text_uses_the_tab_and_pane_vocabulary() {
    let mut problems = Vec::new();
    for spec in ACTIONS {
        let mut texts = vec![spec.description, spec.params];
        match spec.palette {
            Palette::Row { title, .. } => texts.push(title),
            Palette::Hidden { reason } => texts.push(reason),
        }
        for text in texts {
            for old in phux_design::vocabulary::old_names(text) {
                problems.push(format!("{}: {old}", spec.name));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "action text uses an old name for a tab or a pane:\n{}",
        problems.join("\n")
    );
}

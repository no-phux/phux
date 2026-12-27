use std::collections::BTreeMap;

use phux_config::{Action, KeybindingsCfg, ParamAction};

use super::{Group, action_label, legend};

fn pairs(cfg: &KeybindingsCfg) -> Vec<(String, String)> {
    let rows = legend(cfg).into_iter();
    rows.map(|row| (row.keys.join(" "), row.label)).collect()
}

fn cfg_with(prefix: &str, entries: &[(&str, &str)]) -> KeybindingsCfg {
    let prefix_table: BTreeMap<String, Action> = entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Action::Bare((*v).to_owned())))
        .collect();
    KeybindingsCfg {
        prefix: prefix.to_owned(),
        prefix_table,
        ..KeybindingsCfg::default()
    }
}

fn param(action: &str, args: &[(&str, toml::Value)]) -> Action {
    Action::Parameterized(ParamAction {
        action: action.to_owned(),
        args: args
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    })
}

/// Labels read as phrases a person says, not as call syntax, and a
/// binding the palette offers reads as its palette title.
#[test]
fn labels_read_as_phrases() {
    let s = |v: &str| toml::Value::String(v.to_owned());
    let int = toml::Value::Integer;
    let bare = |name: &str| Action::Bare(name.to_owned());
    let cases = [
        (bare("kill-pane"), "Kill pane…"),
        (bare("take-input"), "Take the wheel"),
        (bare("tab-picker"), "Go to tab…"),
        (
            param(
                "resize-pane",
                &[("direction", s("left")), ("amount", int(5))],
            ),
            "Grow pane left",
        ),
        (param("move-tab", &[("delta", int(-1))]), "Move tab left"),
        (
            param("signal-terminal", &[("signal", s("freeze"))]),
            "Freeze pane",
        ),
        (
            param("plugin-action", &[("id", s("summarize"))]),
            "Plugin action summarize",
        ),
    ];
    for (action, want) in cases {
        assert_eq!(action_label(&action), want, "{action:?}");
    }
}

#[test]
fn numeric_tab_jumps_collapse_to_one_row() {
    let mut cfg = cfg_with("C-a", &[("d", "detach")]);
    for i in 0..10u8 {
        cfg.prefix_table.insert(
            i.to_string(),
            param("select-tab", &[("index", toml::Value::Integer(i.into()))]),
        );
    }
    let rows = pairs(&cfg);
    let collapsed = rows.iter().filter(|(_, a)| a == "Go to tab").count();
    assert_eq!(collapsed, 1);
    assert!(rows.iter().any(|(k, _)| k == "0-9"));
    assert!(!rows.iter().any(|(k, _)| k == "0" || k == "9"));
}

/// Two keys for one action are one row; a directional family is one row
/// with its keys in left/down/up/right order.
#[test]
fn duplicate_and_directional_bindings_share_a_row() {
    let s = |v: &str| toml::Value::String(v.to_owned());
    let mut cfg = cfg_with(
        "C-a",
        &[("Space", "command-palette"), (":", "command-palette")],
    );
    for (key, direction) in [("l", "right"), ("h", "left"), ("k", "up"), ("j", "down")] {
        cfg.prefix_table.insert(
            key.to_owned(),
            param("focus-direction", &[("direction", s(direction))]),
        );
    }
    let rows = pairs(&cfg);
    assert!(
        rows.contains(&(": Space".to_owned(), "Command palette".to_owned())),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("h j k l".to_owned(), "Focus".to_owned())),
        "{rows:?}"
    );
    assert_eq!(rows.len(), 2, "{rows:?}");
}

/// A binding sits under the palette's section for its action, not a guess
/// from its name: `}` is a pane's next tab, `T` a new worktree's session.
#[test]
fn a_binding_takes_the_palette_section() {
    assert_eq!(Group::of("next-split-tab"), Group::Pane);
    assert_eq!(Group::of("previous-split-tab"), Group::Pane);
    assert_eq!(Group::of("new-worktree"), Group::Session);
    assert_eq!(Group::of("settings"), Group::Phux);
    // Detach is phux's own chrome in the palette, so here too.
    assert_eq!(Group::of("detach"), Group::Phux);
}

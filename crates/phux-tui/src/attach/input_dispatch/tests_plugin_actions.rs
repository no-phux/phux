//! `plugin-action` dispatch: the action id arrives as `id`, the spelling a
//! config binding can write, or as the older `action`.

use crate::layout::ArrangementDoc;

use super::args::bare_action;
use super::test_support::{act, fx, tid};

fn queues_captured_action(action: &phux_config::keybind::ResolvedAction) -> bool {
    let temp = tempfile::tempdir().unwrap();
    let manifest = temp.path().join("phux-plugin.toml");
    std::fs::write(
        &manifest,
        r#"id = "com.example.tools"
name = "Tools"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "summarize"
title = "Summarize"
command = ["true"]
"#,
    )
    .unwrap();
    let mut fixture = fx(ArrangementDoc::single(tid(1)));
    fixture.plugin_catalog = phux_plugin::catalog::CatalogSnapshot::from_entries(
        &temp.path().join("config.toml"),
        &[phux_config::plugin::PluginConfigEntry {
            manifest,
            enabled: true,
        }],
        1,
    );
    let effects = fixture.run(action);
    assert!(
        effects.job.is_none(),
        "legacy lifetime never belongs to process-wide Jobs"
    );
    let started = fixture.plugin_sessions.queued.is_some();
    assert_eq!(started, !effects.bell, "a run that starts nothing bells");
    started
}

#[test]
fn plugin_action_bound_in_config_runs() {
    let cfg = phux_config::parse_with_defaults(
        "[keybindings.prefix-table]\n\
         S = { action = \"plugin-action\", plugin = \"com.example.tools\", id = \"summarize\" }\n",
        std::path::Path::new("config.toml"),
    )
    .expect("a plugin-action binding parses");
    let binding = cfg.keybindings.prefix_table.get("S").expect("bound");
    assert!(queues_captured_action(
        &phux_config::keybind::ResolvedAction::from(binding)
    ));
}

#[test]
fn plugin_action_without_its_args_bells() {
    assert!(!queues_captured_action(&bare_action("plugin-action")));
    assert!(!queues_captured_action(&act(
        "plugin-action",
        &[("plugin", "com.example.tools".into())]
    )));
}

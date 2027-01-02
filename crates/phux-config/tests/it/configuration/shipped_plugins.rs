//! Real packages and teaching examples, separate from schema validation fixtures.

use phux_config::plugin;

fn repo_manifest(relative: &str) -> Result<std::path::PathBuf, &'static str> {
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is unset")?;
    Ok(std::path::PathBuf::from(crate_dir)
        .join("../..")
        .join(relative))
}

#[test]
fn theme_example_loads() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = repo_manifest("examples/plugins/theme-pack/phux-plugin.toml")?;
    let loaded = plugin::load_plugin_manifest(&manifest)?;
    assert_eq!(loaded.themes[0].name, "phux-dark");
    assert!(loaded.themes[0].path.join("colors.toml").is_file());
    Ok(())
}

#[test]
fn agent_board_example_loads_with_its_ui_table() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = repo_manifest("examples/plugins/agent-board/phux-plugin.toml")?;
    let loaded = plugin::load_plugin_manifest(&manifest)?;
    let ui = loaded.ui.as_ref().ok_or("no [ui] table")?;
    assert_eq!(ui.entry, "ui.js");
    assert_eq!(ui.contract, plugin::UI_CONTRACT);
    assert_eq!(
        ui.capabilities,
        ["panes.read", "panes.focus", "actions.run"]
    );
    assert_eq!(loaded.actions[0].id, "inspect");
    Ok(())
}

/// Every first-party plugin's hooks listen for events the server fires.
#[test]
fn first_party_plugins_hook_real_server_events() -> Result<(), Box<dyn std::error::Error>> {
    for name in ["continuum", "agent-stats", "usage"] {
        let manifest = repo_manifest(&format!("plugins/{name}/phux-plugin.toml"))?;
        let loaded = plugin::load_plugin_manifest(&manifest)?;
        assert!(!loaded.events.is_empty(), "{name}");
        let dead = plugin::dead_events(&loaded);
        assert!(dead.is_empty(), "{name}: {dead:?}");
    }
    Ok(())
}

/// host-stats samples from a startup sidecar, not a hook: hooks die after 30 s.
#[test]
fn host_stats_plugin_runs_its_sampler_as_a_sidecar() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = repo_manifest("plugins/host-stats/phux-plugin.toml")?;
    let loaded = plugin::load_plugin_manifest(&manifest)?;
    assert_eq!(loaded.id, "com.phux.host-stats");
    assert!(loaded.events.is_empty());
    assert_eq!(loaded.startup.len(), 1);
    assert_eq!(loaded.startup[0].command, ["sh", "scripts/run.sh"]);
    assert!(loaded.plugin_root.join("scripts/run.sh").is_file());
    Ok(())
}

#[test]
fn agent_panes_plugin_hooks_real_server_events() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("the test runner sets CARGO_MANIFEST_DIR"),
    )
    .join("../../plugins/agent-panes/phux-plugin.toml");
    let loaded = plugin::load_plugin_manifest(&manifest)?;
    assert_eq!(loaded.id, "com.phux.agent-panes");
    assert_eq!(loaded.events[0].on, "agent-state-changed");
    assert!(phux_config::vocab::HOOK_EVENTS.contains(&loaded.events[0].on.as_str()));
    assert!(loaded.plugin_root.join("agents.py").is_file());
    Ok(())
}

#[test]
fn claude_talk_plugin_only_reads() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = repo_manifest("plugins/claude-talk/phux-plugin.toml")?;
    let loaded = plugin::load_plugin_manifest(&manifest)?;
    assert_eq!(loaded.id, "com.phux.claude-talk");
    assert_eq!(loaded.talks.len(), 1);
    assert_eq!(loaded.talks[0].provider, "claude");
    assert_eq!(loaded.talks[0].command, ["bin/claude-talk"]);
    assert_eq!(loaded.build[0].command, ["sh", "get.sh"]);
    assert!(loaded.plugin_root.join("get.sh").is_file());
    Ok(())
}

#[test]
fn teleport_plugin_declares_session_drop_and_cli_actions() -> Result<(), Box<dyn std::error::Error>>
{
    let manifest = repo_manifest("plugins/teleport/phux-plugin.toml")?;
    let loaded = plugin::load_plugin_manifest(&manifest)?;
    assert_eq!(loaded.id, "com.phux.teleport");
    assert!(loaded.events.is_empty());
    assert_eq!(loaded.actions.len(), 2);
    assert_eq!(loaded.actions[0].id, "drop");
    assert!(
        loaded.actions[0]
            .contexts
            .iter()
            .any(|c| c == "session-drop")
    );
    assert_eq!(loaded.actions[1].id, "teleport");
    assert!(loaded.plugin_root.join("scripts/run.sh").is_file());
    assert!(loaded.plugin_root.join("scripts/teleport.py").is_file());
    Ok(())
}

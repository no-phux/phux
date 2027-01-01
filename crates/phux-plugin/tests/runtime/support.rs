//! A package with an action that talks and one whose output is captured.

use phux_plugin::{ActionContext, ActionSource, ActionTarget, PluginActionRequest};
use std::path::PathBuf;
use std::time::Duration;

pub(super) fn fixture(script: &str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("fixture");
    let root = directory.path();
    std::fs::write(root.join("probe.sh"), script).expect("script");
    std::fs::write(root.join("phux-plugin.toml"), r#"
id = "test.stdio"
name = "Stdio"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "probe"
title = "Probe"
protocol = "stdio-v1"
shortcut = "ctrl+alt+f"
capabilities = ["client.pick", "client.input", "panes.read", "paths.read", "panes.focus", "panes.resize", "panes.open", "panes.close", "panes.paste", "client.notify"]
command = ["/bin/sh", "probe.sh"]
[[actions]]
id = "legacy"
title = "Legacy"
command = ["/bin/sh", "-c", 'printf "%s" "$PHUX_PLUGIN_STATE"']
"#).expect("manifest");
    let config = root.join("config.toml");
    std::fs::write(&config, "[[plugins]]\nmanifest = 'phux-plugin.toml'\n").expect("config");
    (directory, config)
}

pub(super) fn request() -> PluginActionRequest {
    PluginActionRequest {
        plugin_id: "test.stdio".into(),
        action_id: "probe".into(),
        timeout: Some(Duration::from_secs(10)),
        cwd: None,
        context: ActionContext::observed(
            ActionSource::TuiKey,
            Some(19),
            ActionTarget {
                resource_handle: Some("worker/@7".into()),
                instance: Some("original".into()),
                ..Default::default()
            },
        ),
    }
}

//! One package for two lines of phux: `manifest = 2` beside the 1.x sections.

use phux_config::plugin::{self, PluginManifest, PluginManifestError};
use tempfile::TempDir;

use crate::common::write_manifest;

/// Sections 1.x reads, each with something of 2.0's beside it.
const BOTH: &str = r#"
id = "example.both"
name = "Both"
version = "2.0.0"
min_phux_version = "0.0.2"
manifest = 2
requires_features = ["creators"]

[creator]
command = ["both", "serve"]

[[flavors]]
id = "both/chat"

[[actions]]
id = "summarize"
title = "Summarize"
command = ["both", "summarize"]
effect = "opens-block"

[[panes]]
id = "board"
title = "Board"
command = ["both", "board"]

[[panes]]
id = "beside"
title = "Beside"
placement = "beside-caller"
command = ["both", "beside"]

[lua.capabilities]
blocks = ["read"]
"#;

const PLAIN: &str = "id = \"a\"\nname = \"A\"\nversion = \"1.0.0\"\nmin_phux_version = \"0.0.2\"\n";

fn load(text: &str) -> Result<PluginManifest, PluginManifestError> {
    let dir = TempDir::new()?;
    plugin::load_plugin_manifest(&write_manifest(dir.path(), text))
}

#[test]
fn a_package_with_both_forms_loads_and_names_what_it_leaves_out() {
    let loaded = load(BOTH).expect("loads");
    assert_eq!(loaded.id, "example.both");
    let actions: Vec<_> = loaded.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(actions, ["summarize"]);
    let panes: Vec<_> = loaded.panes.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(panes, ["board"], "the pane with a new place is left out");
    let skipped = loaded.skipped.join("\n");
    for part in [
        "requires_features",
        "creator",
        "flavors",
        "actions[summarize].effect",
        "lua.capabilities.blocks",
        "panes[beside] (unknown variant `beside-caller`",
    ] {
        assert!(skipped.contains(part), "{part}: {skipped}");
    }
    assert_eq!(loaded.skipped.len(), 6, "{skipped}");
}

/// Without the line, or with this phux's own form, a key it doesn't know is a
/// mistake in the manifest.
#[test]
fn a_typo_is_still_refused_when_no_newer_form_is_named() {
    for form in ["", "manifest = 1\n"] {
        let text = BOTH.replace("manifest = 2\n", form);
        let refused = load(&text).expect_err("refused").to_string();
        assert!(refused.contains("unknown field"), "{refused}");
    }
    let refused = load(&format!("manifest = \"2\"\n{PLAIN}")).expect_err("refused");
    assert!(refused.to_string().contains("invalid type"), "{refused}");
}

/// A package only for a newer phux says so with the version it needs, and one
/// without what every manifest has is still broken.
#[test]
fn a_newer_form_does_not_excuse_the_rest() {
    let text = BOTH.replace(
        "min_phux_version = \"0.0.2\"",
        "min_phux_version = \"999.0.0\"",
    );
    let refused = load(&text).expect_err("refused").to_string();
    assert!(refused.contains("requires phux >= 999.0.0"), "{refused}");
    let refused = load(&BOTH.replace("name = \"Both\"\n", "")).expect_err("refused");
    assert!(
        refused.to_string().contains("missing field `name`"),
        "{refused}"
    );
}

#[test]
fn a_manifest_of_this_form_leaves_nothing_out() {
    assert_eq!(load(PLAIN).expect("loads").skipped, Vec::<String>::new());
}

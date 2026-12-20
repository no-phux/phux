//! The rows `phux omarchy setup` adds to Omarchy's menu.

/// Rows `setup` adds to Omarchy's menu: Install > AI > Phux
/// until the desktop app is installed, and Learn > Phux beside Omarchy's own
/// multiplexers. Each line is one JSONC entry.
pub(super) fn menu_block(phux: &str) -> String {
    let rune = serde_json::json!({
        "icon": "",
        "label": "Phux",
        "description": "phux sessions and agents in one window",
        "when": "! omarchy-cmd-present phux-rune && [[ ! -x $HOME/.local/bin/phux-rune ]]",
        "action": "omarchy-launch-floating-terminal-with-presentation 'curl -fsSL https://phux.sh/install | sh -s -- --rune'",
    });
    let keys = serde_json::json!({
        "icon": "",
        "label": "Phux",
        "action": format!(
            "sh -c '{phux} omarchy keys | omarchy-menu-select \"Phux keybindings\" -- --width 800'"
        ),
    });
    format!("\"install.ai.phux-rune\": {rune},\n\"learn.phux-keybindings\": {keys},")
}

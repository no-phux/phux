//! `[keybindings]`: the prefix, the prefix and global tables, key modes,
//! and the action shape every binding, hook, and status slot shares.

#![allow(clippy::derive_partial_eq_without_eq)] // `toml::Value` is not `Eq`

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::keybind::KeyChord;

/// `[keybindings]` table: prefix key, prefix-table, global table, and key
/// modes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KeybindingsCfg {
    /// Prefix chord (default `C-a`; some emulators swallow `C-Space`).
    pub prefix: String,
    /// Keep the shipped bindings. `false` starts from an empty keymap: only
    /// your own layers' bindings apply, plus the shipped `command-palette`
    /// keys unless you bind the palette yourself.
    pub defaults: bool,
    /// Bindings that fire after the prefix.
    #[serde(rename = "prefix-table")]
    pub prefix_table: BTreeMap<String, Action>,
    /// Bindings that fire any time.
    pub global: BTreeMap<String, Action>,
    /// Key modes (`[keybindings.modes.<name>]`): named tables whose bindings
    /// fire without the prefix while `enter-mode` has the mode active.
    pub modes: BTreeMap<String, BTreeMap<String, Action>>,
    /// Per-mode options (`[keybindings.mode-options.<name>]`).
    #[serde(rename = "mode-options")]
    pub mode_options: BTreeMap<String, ModeOptions>,
    /// Show the which-key popup when no chord follows the prefix within
    /// [`Self::which_key_delay_ms`].
    #[serde(rename = "which-key")]
    pub which_key: bool,
    /// Milliseconds after the prefix before the which-key popup shows.
    #[serde(rename = "which-key-delay-ms")]
    pub which_key_delay_ms: u64,
    /// Stay in copy mode after `y` copies, dropping the selection.
    #[serde(rename = "copy-mode-stay")]
    pub copy_mode_stay: bool,
    /// Prefix-table keys a config layer removed with `"none"`, as chord
    /// sequences (any spelling). Recorded when the layers settle, never read
    /// from TOML, so a plugin's manifest `keys` cannot claim a key you
    /// unbound.
    #[serde(skip)]
    pub unbound: BTreeSet<Vec<KeyChord>>,
    /// Global (`None`) and mode keys explicitly unbound before Lua and
    /// portable shortcuts are installed. Prefix bindings are independent.
    #[serde(skip)]
    pub unbound_direct: BTreeSet<(Option<String>, Vec<KeyChord>)>,
}

impl Default for KeybindingsCfg {
    fn default() -> Self {
        Self {
            prefix: "C-a".to_owned(),
            defaults: true,
            prefix_table: BTreeMap::new(),
            global: BTreeMap::new(),
            modes: BTreeMap::new(),
            mode_options: BTreeMap::new(),
            which_key: true,
            which_key_delay_ms: 400,
            copy_mode_stay: false,
            unbound: BTreeSet::new(),
            unbound_direct: BTreeSet::new(),
        }
    }
}

/// `[keybindings.mode-options.<name>]`: how a key mode treats keys it does
/// not bind.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub struct ModeOptions {
    /// Swallow keys the mode does not bind instead of handling them as they
    /// are outside the mode (prefix and global bindings, then the pane).
    pub exclusive: bool,
}

/// An action attached to a binding, hook, or status slot: a bare name or an
/// inline table (`docs/config.md`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Action {
    /// `"detach"`. An older name (`new-window`) reads as the one it stands
    /// for (`new-tab`).
    Bare(#[serde(deserialize_with = "canonical_name")] String),
    /// `{ action = "new-pane", direction = "vertical" }`.
    Parameterized(ParamAction),
}

/// Parameterized action. Per-action argument validation lives in the
/// dispatcher, not here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ParamAction {
    /// The action name. Hooks spell it `kind`; both are accepted. An older
    /// name (`new-window`) reads as the one it stands for (`new-tab`).
    #[serde(alias = "kind", deserialize_with = "canonical_name")]
    pub action: String,
    /// Remaining inline-table fields.
    #[serde(flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub args: BTreeMap<String, toml::Value>,
}

/// An action name as written, read as its canonical name
/// ([`crate::vocab::canonical_action`]), so dispatchers, the palette and
/// `phux config keys` see one name per action.
fn canonical_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    Ok(crate::vocab::canonical_action(&name).to_owned())
}

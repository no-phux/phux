//! Small tables every client reads: `defaults.clipboard-*`
//! (`docs/program-sequences.md#clipboard-osc-52`), `[experimental]`,
//! `[organize]` and `[update]`.

use serde::{Deserialize, Serialize};

/// What a client does with an OSC 52 clipboard read from its focused pane.
/// Ghostty's `clipboard-read`.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum ClipboardRead {
    /// Answer with the client's clipboard.
    Allow,
    /// Ask before answering.
    Ask,
    /// Never answer (default).
    #[default]
    Deny,
}

/// What a client does with an OSC 52 clipboard write from a pane
/// (`defaults.clipboard-write`). Ghostty's `clipboard-write`.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum ClipboardWrite {
    /// Set the host clipboard (default, as Ghostty and tmux).
    #[default]
    Allow,
    /// Ask before setting it.
    Ask,
    /// Drop the write.
    Deny,
}

/// The `[defaults]` keys a client reads; the rest belong to the server and
/// the terminal UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ClientDefaults {
    /// `defaults.clipboard-read`.
    pub clipboard_read: ClipboardRead,
    /// `defaults.clipboard-write`.
    pub clipboard_write: ClipboardWrite,
    /// `defaults.attach-session`: the session a new window opens.
    pub attach_session: Option<String>,
}

/// `[experimental]`: superseded by `[labs]` ([`crate::labs`]). Its one key
/// is still honored when `[labs]` leaves the same lab unset.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ExperimentalCfg {
    /// Deprecated: use `[labs] predictive-echo`, which wins when both are set.
    #[serde(rename = "predictive-echo")]
    pub predictive_echo: Option<bool>,
}

/// `[organize]` table: who judges where panes belong for `phux organize`.
/// Read by the client that runs it, never by the server.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct OrganizeCfg {
    /// Ask `TypeSafe`'s Jev to judge, sending pane metadata off the machine.
    /// Unset or false means repository matching, even with a key.
    pub jev: bool,
    /// Argv whose trimmed stdout is the `TypeSafe` API key, run when `jev`
    /// is true and `TYPESAFE_API_KEY` is unset. Unset means the environment only.
    pub jev_key_command: Option<Vec<String>>,
    /// Decide by repository matching only and send nothing off the machine.
    pub offline: bool,
}

/// `[update]` table: the terminal UI's background release check
/// (`docs/privacy.md`). `phux update` still checks when run.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct UpdateCfg {
    /// Look for a newer release in the background when a client attaches
    /// and say so in a toast. `false` sends nothing.
    pub check: bool,
}

impl Default for UpdateCfg {
    fn default() -> Self {
        Self { check: true }
    }
}

/// The `[notifications]` keys the desktop app falls back to where
/// `[rune.activity]` leaves a status unset. The terminal UI owns the table
/// and checks the rest of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ClientNotifications {
    /// `[notifications] blocked`.
    pub blocked: Option<bool>,
    /// `[notifications] done`.
    pub done: Option<bool>,
    /// `[notifications] sound`.
    pub sound: Option<bool>,
    /// `[notifications] suppress-focused`.
    pub suppress_focused: Option<bool>,
}

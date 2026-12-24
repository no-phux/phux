//! `[developer]` and `[labs]`: developer mode, and the feature flags every
//! part of phux reads from one registry.
//!
//! A lab is a feature that ships turned off (or decided for you) until it is
//! ready. Each one is a row of [`LABS`]; `[labs]` in `config.toml` holds the
//! person's choices by id. The server, the CLI, the terminal UI and the app read
//! the same file, so one choice reaches the whole system: [`Lab::scope`]
//! says which part acts on it. Every client lists Labs in its Settings;
//! `[developer] mode` is observability, never a gate on them.
//!
//! The table is a map, not a schema struct, so a lab retired from [`LABS`]
//! stays loadable in an old file: `phux config check` names it instead of
//! the config failing to load.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ExperimentalCfg;

/// Where a lab's behavior lives, and so which process must re-read the file
/// before a change shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LabScope {
    /// The server acts on it: `phux config reload`, or the next start.
    Server,
    /// Each client acts on it for itself, on its next attach.
    Client,
    /// The server and the clients both act on it.
    System,
}

impl LabScope {
    /// The word a settings page or `phux config labs` shows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Client => "client",
            Self::System => "system",
        }
    }
}

/// One feature flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lab {
    /// The key under `[labs]`: kebab-case, stable for the lab's life.
    pub id: &'static str,
    /// The name a settings page shows.
    pub title: &'static str,
    /// One or two sentences: what turning it on does, and what unset means.
    pub detail: &'static str,
    /// Which part of phux acts on it.
    pub scope: LabScope,
    /// What the lab does when `[labs]` leaves it unset. `None` means the
    /// lab decides per use (see its detail).
    pub default: Option<bool>,
}

/// `[labs] predictive-echo`: the app's predictive local echo.
pub const PREDICTIVE_ECHO: &str = "predictive-echo";

/// `[labs] opencode-timeline`: the app draws an `OpenCode` session's own timeline.
pub const OPENCODE_TIMELINE: &str = "opencode-timeline";

/// `[labs] opencode-auto-view`: a shown terminal opens its new `OpenCode` conversation in the native timeline.
pub const OPENCODE_AUTO_VIEW: &str = "opencode-auto-view";

/// `[labs] plugin-ui`: the desktop app runs plugins' `[ui]` scripts in the window.
pub const PLUGIN_UI: &str = "plugin-ui";

/// `[labs] bypane-companion`: mobile app navigation between bypane and its launch pane.
pub const BYPANE_COMPANION: &str = "bypane-companion";

/// `[labs] flood-screens`: the app follows a flooding pane as screens.
pub const FLOOD_SCREENS: &str = "flood-screens";

/// `[labs] resync-logs`: log routine terminal backpressure recovery.
pub const RESYNC_LOGS: &str = "resync-logs";

/// `[labs] block-model`: the server keeps the coming 2.0 model beside its records and compares them.
pub const BLOCK_MODEL: &str = "block-model";

/// `[labs] blood-ui`: `phux attach` uses the terminal UI written in Blood, where phux carries it.
pub const BLOOD_UI: &str = "blood-ui";

/// Every lab, in display order.
pub const LABS: &[Lab] = &[
    Lab {
        id: PREDICTIVE_ECHO,
        title: "Predictive echo",
        detail: "Shows your typing before the computer confirms it, so a slow \
                 connection feels quick. On by default for remote computers, and \
                 on the phone once the connection is slow. The terminal UI \
                 ignores it.",
        scope: LabScope::Client,
        default: None,
    },
    Lab {
        id: OPENCODE_TIMELINE,
        title: "OpenCode timeline",
        detail: "Show OpenCode conversations alongside terminals in Sessions on phone and desktop. \
                 On by default in app builds with OpenCode support.",
        scope: LabScope::Client,
        default: Some(true),
    },
    Lab {
        id: OPENCODE_AUTO_VIEW,
        title: "OpenCode auto view",
        detail: "When OpenCode starts in the terminal on screen, switch that pane to its OpenCode \
                 timeline automatically. Switch back to Terminal whenever you like. Off by default, \
                 and requires OpenCode timeline.",
        scope: LabScope::Client,
        default: Some(false),
    },
    Lab {
        id: PLUGIN_UI,
        title: "Plugin UI",
        detail: "Lets plugins add sidebar sections, title bar items and commands, \
                 once you allow what each one asks for. Needs a phux desktop app built \
                 with this preview; others ignore it. Off by default.",
        scope: LabScope::Client,
        default: Some(false),
    },
    Lab {
        id: BYPANE_COMPANION,
        title: "bypane companion",
        detail: "On a phone, adds a shortcut between bypane and the pane that opened \
                 it. Needs a bypane version that knows phux. Off by default.",
        scope: LabScope::Client,
        default: Some(false),
    },
    Lab {
        id: FLOOD_SCREENS,
        title: "Smooth output floods",
        detail: "When a pane prints faster than the connection carries, shows its live \
                 screen instead of every byte, and brings back its history once it is \
                 quiet. Needs a phux server with this preview; others ignore it. Off by \
                 default; applies on the next connection.",
        scope: LabScope::Client,
        default: Some(false),
    },
    Lab {
        id: RESYNC_LOGS,
        title: "Terminal resync logs",
        detail: "Log each full terminal output queue that triggers a resync. Off by default; \
                 failed recoveries still warn. Apply with phux config reload.",
        scope: LabScope::Server,
        default: Some(false),
    },
    Lab {
        id: BLOCK_MODEL,
        title: "2.0 model check",
        detail: "The server repeats every change to sessions, tabs and panes in the form \
                 phux 2.0 will use, and logs any difference. Nothing uses the result. Off by \
                 default. Apply with phux config reload.",
        scope: LabScope::Server,
        default: Some(false),
    },
    Lab {
        id: BLOOD_UI,
        title: "Blood terminal UI",
        detail: "phux attach draws with the terminal UI written in Blood. Only phux from the \
                 blood channel has it, where it is on by default; turn it off for the Rust one. \
                 PHUX_UI=rust does the same for one command.",
        scope: LabScope::Client,
        default: Some(true),
    },
];

/// The lab registered under `id`, if any.
#[must_use]
pub fn lab(id: &str) -> Option<&'static Lab> {
    LABS.iter().find(|lab| lab.id == id)
}

/// `[developer]`: settings for people working on phux or on top of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DeveloperCfg {
    /// Developer mode: observability for working on phux, such as the desktop
    /// app's performance overlay. Labs never depend on it.
    pub mode: bool,
}

/// `[labs]`: lab id to on or off. An absent id is the lab's default.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(transparent)]
pub struct LabsCfg {
    /// Lab id (a [`LABS`] row) to the person's choice.
    pub flags: BTreeMap<String, bool>,
}

impl LabsCfg {
    /// The choice `[labs]` makes for `id`, or `None` when it leaves it unset.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<bool> {
        self.flags.get(id).copied()
    }

    /// Whether `id` is on: the file's choice, else the lab's default, else
    /// off (an unknown id, or a lab that decides per use).
    #[must_use]
    pub fn enabled(&self, id: &str) -> bool {
        self.get(id)
            .or_else(|| lab(id).and_then(|lab| lab.default))
            .unwrap_or(false)
    }

    /// Ids set in the file that [`LABS`] does not register.
    pub fn unknown(&self) -> impl Iterator<Item = &str> {
        self.flags
            .keys()
            .map(String::as_str)
            .filter(|id| lab(id).is_none())
    }

    /// The explicit predictive-echo choice: `[labs]` first, then the
    /// `[experimental] predictive-echo` key it replaced.
    #[must_use]
    pub fn predictive_echo(&self, legacy: &ExperimentalCfg) -> Option<bool> {
        self.get(PREDICTIVE_ECHO).or(legacy.predictive_echo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_kebab_case() {
        let mut seen = std::collections::BTreeSet::new();
        for lab in LABS {
            assert!(seen.insert(lab.id), "duplicate lab {}", lab.id);
            assert!(
                lab.id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{} is not kebab-case",
                lab.id
            );
            assert!(lab.detail.ends_with('.'), "{}", lab.id);
        }
    }

    #[test]
    fn labs_wins_over_the_legacy_key() {
        let legacy = ExperimentalCfg {
            predictive_echo: Some(true),
        };
        let mut labs = LabsCfg::default();
        assert_eq!(labs.predictive_echo(&legacy), Some(true));
        assert_eq!(labs.predictive_echo(&ExperimentalCfg::default()), None);
        labs.flags.insert(PREDICTIVE_ECHO.to_owned(), false);
        assert_eq!(labs.predictive_echo(&legacy), Some(false));
    }

    #[test]
    fn unknown_ids_are_reported_and_off() {
        let labs: LabsCfg = toml::from_str("retired-lab = true\npredictive-echo = false\n")
            .expect("a retired lab still loads");
        assert_eq!(labs.unknown().collect::<Vec<_>>(), ["retired-lab"]);
        assert!(!labs.enabled(PREDICTIVE_ECHO));
    }
}

//! `[rune.keys]` over the command table, and `[rune] key-defaults`.

use std::collections::{BTreeMap, BTreeSet};

use super::{COMMANDS, Chord, Shortcut, id};

/// Window-local effective bindings. Replacement removes old plugin defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keymap {
    /// Canonical chords; `None` takes the chord away from the table.
    user: Vec<(String, Option<Shortcut>)>,
    defaults: bool,
    plugins: BTreeMap<String, (String, String)>,
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    explicit: BTreeSet<String>,
    /// `[rune.keys]` sequences and modes.
    sequences: crate::keys::sequence::Sequences,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new(&BTreeMap::new(), true)
    }
}

impl Keymap {
    pub(crate) fn new(keys: &BTreeMap<String, String>, defaults: bool) -> Self {
        Self::read(keys, defaults).0
    }

    /// Built-ins and plugins share one canonical chord namespace.
    pub(super) fn read(keys: &BTreeMap<String, String>, defaults: bool) -> (Self, Vec<String>) {
        let mut user = Vec::new();
        let mut plugins = BTreeMap::new();
        let mut problems = Vec::new();
        let mut explicit = BTreeSet::new();
        for (chord, name) in keys {
            // Sequences and invalid keys still reserve their spelling.
            if chord.contains('>') {
                explicit.insert(canonical(chord));
                continue;
            }
            let Ok(shortcut) = chord.parse::<rune::Shortcut>() else {
                explicit.insert(chord.trim().to_ascii_lowercase());
                problems.push(format!("{chord}: invalid native shortcut"));
                continue;
            };
            let key = shortcut.to_string();
            if !explicit.insert(key.clone()) {
                problems.push(format!("{chord}: duplicate canonical shortcut"));
                continue;
            }
            match (name.as_str(), plugin_name(name)) {
                ("none", _) => user.push((key, None)),
                (_, Some(plugin)) => {
                    // Reserve the chord even when this plugin is currently unavailable.
                    plugins.insert(key.clone(), plugin);
                    user.push((key, None));
                }
                _ => match named(name) {
                    Some(action) => user.push((key, Some(action))),
                    None => problems.push(format!("{chord}: no command named {name}")),
                },
            }
        }
        let map = Self {
            user,
            defaults,
            plugins,
            #[cfg(any(test, target_os = "linux", target_os = "macos"))]
            explicit,
            sequences: crate::keys::sequence::Sequences::default(),
        };
        (map, problems)
    }

    /// `[rune]`'s keys: its chords, its sequences and modes, and the
    /// which-key delay.
    pub(crate) fn from_file(file: &phux_config_core::RuneCfg) -> Self {
        let mut map = Self::new(&file.keys, file.key_defaults != Some(false));
        map.sequences =
            crate::keys::sequence::Sequences::read(&file.keys, file.which_key_delay_ms).0;
        map
    }

    /// The sequences and modes `[rune.keys]` binds.
    pub(crate) const fn sequences(&self) -> &crate::keys::sequence::Sequences {
        &self.sequences
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn plugin_default(&mut self, chord: &str, plugin: &str, action: &str) {
        if !self.defaults {
            return;
        }
        let chord = canonical(chord);
        if !self.explicit.contains(&chord) && !self.builtin_spelling(&chord) {
            self.plugins
                .entry(chord)
                .or_insert_with(|| (plugin.to_owned(), action.to_owned()));
        }
    }

    /// A key the person's own Lua file binds: like a `[rune.keys]` line,
    /// it takes the chord from a built-in command, but `[rune.keys]` keeps
    /// what it names. Binding a chord again replaces it.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn bind_plugin(&mut self, chord: &str, plugin: &str, action: &str) {
        let Ok(shortcut) = chord.parse::<rune::Shortcut>() else {
            return;
        };
        let chord = shortcut.to_string();
        if self.explicit.contains(&chord) {
            return;
        }
        self.plugins
            .insert(chord.clone(), (plugin.to_owned(), action.to_owned()));
        self.unbind_default(&chord);
    }

    /// Take `chord` from the built-in command it runs, unless `[rune.keys]`
    /// names it.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn unbind_default(&mut self, chord: &str) {
        let chord = canonical(chord);
        if !self.explicit.contains(&chord) && !self.user.iter().any(|(key, _)| *key == chord) {
            self.user.push((chord, None));
        }
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn occupied(&self) -> BTreeSet<String> {
        let mut occupied = self.explicit.clone();
        occupied.extend(
            COMMANDS
                .iter()
                .flat_map(super::Command::chords)
                .filter(|chord| self.action(**chord).is_some())
                .map(|chord| canonical(&chord.accelerator())),
        );
        occupied
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    fn builtin_spelling(&self, chord: &str) -> bool {
        COMMANDS
            .iter()
            .flat_map(super::Command::chords)
            .any(|c| canonical(&c.accelerator()) == chord && self.action(*c).is_some())
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn plugin(&self, chord: Chord) -> Option<&(String, String)> {
        if self.plugins.is_empty() {
            return None;
        }
        self.plugins.get(&canonical(&chord.accelerator()))
    }

    pub(crate) fn action(&self, chord: Chord) -> Option<Shortcut> {
        if !self.user.is_empty() {
            let spelled = canonical(&chord.accelerator());
            if let Some((_, action)) = self.user.iter().find(|(key, _)| *key == spelled) {
                return *action;
            }
        }
        COMMANDS
            .iter()
            .find(|c| c.chords().contains(&chord))
            .map(|c| c.action)
            .filter(|action| self.keeps_default(*action))
    }

    fn keeps_default(&self, action: Shortcut) -> bool {
        self.defaults
            || (ESCAPE_HATCH.contains(&action) && self.user.iter().all(|(_, a)| *a != Some(action)))
    }

    pub(crate) fn chords(&self, action: Shortcut) -> Vec<String> {
        let mut chords: Vec<_> = self
            .user
            .iter()
            .filter(|(_, a)| *a == Some(action))
            .map(|(c, _)| c.clone())
            .collect();
        if let Some(command) = super::command(action) {
            chords.extend(
                command
                    .chords()
                    .iter()
                    .filter(|c| self.action(**c) == Some(action))
                    .map(|c| canonical(&c.accelerator())),
            );
        }
        chords.extend(self.sequences.spelled(action));
        let mut seen = BTreeSet::new();
        chords.retain(|chord| seen.insert(chord.clone()));
        chords
    }

    /// The command `chord` (any spelling) runs here, if any.
    pub(crate) fn owner_of(&self, chord: &str) -> Option<Shortcut> {
        let spelled = canonical(chord);
        if let Some((_, action)) = self.user.iter().find(|(key, _)| *key == spelled) {
            return *action;
        }
        (COMMANDS.iter().flat_map(super::Command::chords))
            .find(|c| canonical(&c.accelerator()) == spelled)
            .and_then(|c| self.action(*c))
    }

    /// The plugin and action `chord` (any spelling) runs, or is kept for
    /// while the plugin is away: a `[rune.keys]` line or a plugin's own
    /// default.
    pub(crate) fn plugin_owner(&self, chord: &str) -> Option<&(String, String)> {
        self.plugins.get(&canonical(chord))
    }

    pub(crate) fn hint(&self, action: Shortcut) -> String {
        self.chords(action)
            .first()
            .map_or_else(String::new, |c| display(c))
    }

    pub(crate) fn hints(&self, action: Shortcut) -> String {
        self.chords(action)
            .iter()
            .map(|chord| display(chord))
            .collect::<Vec<_>>()
            .join("  ")
    }

    pub(crate) fn keycaps(&self, action: Shortcut) -> Vec<String> {
        let chords = self.chords(action);
        let Some(first) = chords.first() else {
            return Vec::new();
        };
        if let Some(command) = super::command(action)
            && command
                .chords()
                .first()
                .is_some_and(|c| canonical(&c.accelerator()) == *first)
        {
            return command.keycaps();
        }
        first
            .parse::<rune::Shortcut>()
            .map_or_else(|_| Vec::new(), |c| c.keycaps())
    }

    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn plugin_hint(&self, plugin: &str, action: &str) -> String {
        self.plugins
            .iter()
            .filter(|(_, (p, a))| p == plugin && a == action)
            .map(|(c, _)| display(c))
            .collect::<Vec<_>>()
            .join("  ")
    }
}

/// A chord as this platform writes it; a sequence's keys apart, as
/// `ctrl+b>v` is "⌃B V" on macOS and "Ctrl+B V" elsewhere.
pub(crate) fn display(chord: &str) -> String {
    if chord.contains('>') {
        return chord.split('>').map(display).collect::<Vec<_>>().join(" ");
    }
    chord.parse::<rune::Shortcut>().map_or_else(
        |_| chord.to_owned(),
        |c| {
            c.keycaps()
                .join(if cfg!(any(target_os = "macos", target_os = "ios")) {
                    ""
                } else {
                    "+"
                })
        },
    )
}

fn plugin_name(name: &str) -> Option<(String, String)> {
    let qualified = name.strip_prefix("plugin:")?;
    let (plugin, action) = if qualified.starts_with('[') {
        serde_json::from_str::<(String, String)>(qualified).ok()?
    } else {
        let (plugin, action) = qualified.split_once('/')?;
        (plugin.to_owned(), action.to_owned())
    };
    (!plugin.is_empty() && !action.is_empty()).then_some((plugin, action))
}

/// The commands whose built-in chords stay with `key-defaults = false`
/// until `[rune.keys]` binds them: the way to everything else.
const ESCAPE_HATCH: [Shortcut; 2] = [Shortcut::Palette, Shortcut::Settings];

/// Rune's canonical aliases share the portable ctrl/alt/shift/super ordering.
pub(crate) fn canonical(chord: &str) -> String {
    chord.parse::<rune::Shortcut>().map_or_else(
        |_| chord.trim().to_ascii_lowercase(),
        |chord| chord.to_string(),
    )
}

/// The command `[rune.keys]` names `name`.
pub(crate) fn named(name: &str) -> Option<Shortcut> {
    // Older names: before `scroll-to-top` and `scroll-to-bottom`, and the
    // split's tabs before they matched the terminal UI's names; and the pane
    // and host words the commands are titled with.
    let name = match name {
        "scroll-top" => "scroll-to-top",
        "scroll-bottom" => "scroll-to-bottom",
        "next-slot-tab" => "next-split-tab",
        "previous-slot-tab" => "previous-split-tab",
        "close-pane" => "close-terminal",
        "next-pane" => "next-terminal",
        "previous-pane" => "previous-terminal",
        "next-pane-in-session" => "next-terminal-in-session",
        "previous-pane-in-session" => "previous-terminal-in-session",
        "hosts" => "machines",
        name => name,
    };
    (COMMANDS.iter().map(|command| command.action)).find(|a| id(*a) == name)
}

/// Validate preferences; effective bindings are installed per window by Keymap.
pub(crate) fn bind(keys: &phux_config_core::RuneKeys, defaults: bool) -> Vec<String> {
    let mut problems = Keymap::read(keys, defaults).1;
    problems.extend(crate::keys::sequence::Sequences::read(keys, None).1);
    problems
}

/// What a chord does here, if anything.
#[cfg(test)]
pub(crate) fn action_of(chord: Chord) -> Option<Shortcut> {
    Keymap::default().action(chord)
}

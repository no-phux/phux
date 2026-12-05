//! `[rune.keys]` over the command table, and `[rune] key-defaults`.

use super::{COMMANDS, Chord, Shortcut, id};

/// Chords from `[rune.keys]`; `None` takes the chord away from the table.
type Bound = Vec<(String, Option<Shortcut>)>;

/// Window-local effective bindings. Replacement removes old plugin defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keymap {
    user: Bound,
    defaults: bool,
    plugins: std::collections::BTreeMap<String, (String, String)>,
    explicit: std::collections::BTreeSet<String>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new(&std::collections::BTreeMap::new(), true)
    }
}

impl Keymap {
    pub(crate) fn new(keys: &std::collections::BTreeMap<String, String>, defaults: bool) -> Self {
        let (user, _) = user_keys(keys);
        let mut map = Self {
            user,
            defaults,
            plugins: std::collections::BTreeMap::new(),
            explicit: keys.keys().map(|k| canonical(k)).collect(),
        };
        for (chord, name) in keys {
            if let Some((plugin, action)) = plugin_name(name) {
                map.plugins
                    .insert(canonical(chord), (plugin.to_owned(), action.to_owned()));
                // Reserve the chord even when this plugin is currently unavailable.
                map.user.push((canonical(chord), None));
            }
        }
        map
    }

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

    fn builtin_spelling(&self, chord: &str) -> bool {
        COMMANDS
            .iter()
            .flat_map(super::Command::chords)
            .any(|c| c.accelerator() == chord && self.action(*c).is_some())
    }

    pub(crate) fn plugin(&self, chord: Chord) -> Option<&(String, String)> {
        self.plugins.get(&chord.accelerator())
    }

    pub(crate) fn action(&self, chord: Chord) -> Option<Shortcut> {
        lookup(&self.user, self.defaults, chord)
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
                    .map(|c| c.accelerator()),
            );
        }
        let mut seen = std::collections::BTreeSet::new();
        chords.retain(|chord| seen.insert(chord.clone()));
        chords
    }

    pub(crate) fn hint(&self, action: Shortcut) -> String {
        self.chords(action)
            .first()
            .map_or_else(String::new, |c| display(c))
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
                .is_some_and(|c| c.accelerator() == *first)
        {
            return command.keycaps();
        }
        first
            .parse::<rune::Shortcut>()
            .map_or_else(|_| Vec::new(), |c| c.keycaps())
    }

    pub(crate) fn plugin_hint(&self, plugin: &str, action: &str) -> String {
        self.plugins
            .iter()
            .filter(|(_, (p, a))| p == plugin && a == action)
            .map(|(c, _)| display(c))
            .collect::<Vec<_>>()
            .join("  ")
    }
}

fn display(chord: &str) -> String {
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

fn plugin_name(name: &str) -> Option<(&str, &str)> {
    let (plugin, action) = name.strip_prefix("plugin:")?.split_once('/')?;
    (!plugin.is_empty() && !action.is_empty()).then_some((plugin, action))
}

/// The commands whose built-in chords stay with `key-defaults = false`
/// until `[rune.keys]` binds them: the way to everything else.
const ESCAPE_HATCH: [Shortcut; 2] = [Shortcut::Palette, Shortcut::Settings];

/// A chord as the table spells it: lower case, modifiers in `cmd`, `ctrl`,
/// `alt`, `shift` order, then the key.
fn canonical(chord: &str) -> String {
    let lower = chord.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('+').map(str::trim).collect();
    let key = parts.pop().unwrap_or_default();
    let held = ["cmd", "ctrl", "alt", "shift"]
        .into_iter()
        .filter(|name| parts.contains(name));
    held.chain([key]).collect::<Vec<_>>().join("+")
}

/// Read `[rune.keys]`: the bindings, and a line for each one not understood.
pub(super) fn user_keys(keys: &std::collections::BTreeMap<String, String>) -> (Bound, Vec<String>) {
    let mut problems = Vec::new();
    let mut bound = Vec::new();
    for (chord, name) in keys {
        // The names before `scroll-to-top` and `scroll-to-bottom`.
        let name = match name.as_str() {
            "scroll-top" => "scroll-to-top",
            "scroll-bottom" => "scroll-to-bottom",
            name => name,
        };
        let action = COMMANDS.iter().map(|command| command.action);
        match (name, action.into_iter().find(|a| id(*a) == name)) {
            ("none", _) => bound.push((canonical(chord), None)),
            (_, Some(action)) => bound.push((canonical(chord), Some(action))),
            (_, None) if plugin_name(name).is_some() => {}
            (_, None) => problems.push(format!("{chord}: no command named {name}")),
        }
    }
    (bound, problems)
}

/// Install `[rune.keys]` for this run, over the built-in chords unless
/// `defaults` is false, and return what was not understood.
pub(crate) fn bind(
    keys: &std::collections::BTreeMap<String, String>,
    defaults: bool,
) -> Vec<String> {
    let _ = defaults;
    user_keys(keys).1
}

/// What `chord` does: a `[rune.keys]` binding, else the table's chord when
/// `defaults` holds or it reaches an unbound [`ESCAPE_HATCH`] command.
pub(super) fn lookup(
    user: &[(String, Option<Shortcut>)],
    defaults: bool,
    chord: Chord,
) -> Option<Shortcut> {
    let spelled = chord.accelerator();
    if let Some((_, action)) = user.iter().find(|(key, _)| *key == spelled) {
        return *action;
    }
    let kept = |action: Shortcut| {
        defaults || (ESCAPE_HATCH.contains(&action) && user.iter().all(|(_, a)| *a != Some(action)))
    };
    COMMANDS
        .iter()
        .find(|command| command.chords().contains(&chord))
        .map(|command| command.action)
        .filter(|action| kept(*action))
}

/// What a chord does here, if anything.
#[cfg(test)]
pub(crate) fn action_of(chord: Chord) -> Option<Shortcut> {
    Keymap::default().action(chord)
}

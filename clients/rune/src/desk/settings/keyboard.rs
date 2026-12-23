//! Settings → Keyboard: record, steal and restore a command's shortcut in
//! the app. Each change is saved to `[rune.keys]` in config.toml, where
//! every window and `phux config` read it, and the window's keys follow
//! at once.

use std::collections::BTreeMap;

use phux_config::settings::Edit;
use rune::ShortcutError;
use rune_kit::ShortcutRecorderState;

use crate::desk::{Desk, NoticeKind};
use crate::keys::{Shortcut, canonical, command, command_id};

/// The Keyboard page's state.
#[derive(Debug, Default)]
pub struct KeyboardUi {
    /// Each command's recorder, by `[rune.keys]` id, made when first used.
    pub recorders: BTreeMap<String, ShortcutRecorderState>,
    /// A recorded chord another command holds, until Use New or Keep.
    pub conflict: Option<Conflict>,
    /// Where the keys are saved: config.toml when `None`, except in tests,
    /// which never write the real file.
    pub path: Option<std::path::PathBuf>,
}

/// A recorded chord that another command or a plugin action already
/// answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub action: Shortcut,
    /// The chord, as `[rune.keys]` spells it.
    pub chord: String,
    /// The holder's title, as the question names it.
    pub owner: String,
}

/// Chords the system keeps for itself, which no window ever sees.
const RESERVED: &[&str] = if cfg!(target_os = "macos") {
    &[
        "super+q",
        "super+h",
        "alt+super+h",
        "super+m",
        "super+tab",
        "shift+super+tab",
        "super+space",
        "super+backquote",
        "alt+super+escape",
        "shift+super+3",
        "shift+super+4",
        "shift+super+5",
    ]
} else {
    &["alt+tab", "alt+f4", "ctrl+alt+delete", "super+l"]
};

/// One `[rune.keys]` change: a chord and its command, or `None` to remove
/// the chord's line.
type KeyEdit = (String, Option<String>);

/// Whether a `[rune.keys]` chord line changes `action`: it names the action,
/// or its chord is one of the action's built-in chords. `defaults` is built
/// only when a line does not name the action.
fn changes_action(
    action: Shortcut,
    id: &str,
    defaults: &mut Option<Vec<String>>,
    (chord, name): (&String, &String),
) -> bool {
    if name.as_str() == id {
        return true;
    }
    let defaults = defaults
        .get_or_insert_with(|| command(action).map_or_default(crate::keys::Command::defaults));
    let chord = canonical(chord);
    defaults.contains(&chord)
}

impl Desk {
    /// `action`'s recorder, made from its shortcut as it stands.
    pub(crate) fn shortcut_recorder(&mut self, action: Shortcut) -> &mut ShortcutRecorderState {
        let chord = self.recorded_chord(action);
        let recorders = &mut self.settings_ui.keyboard.recorders;
        (recorders.entry(command_id(action))).or_insert_with(|| ShortcutRecorderState::new(chord))
    }

    /// The chord a recorder shows for `action`: its first, unless that is a
    /// sequence, which no recorder holds.
    pub(crate) fn recorded_chord(&self, action: Shortcut) -> Option<rune::Shortcut> {
        (self.features.keys.chords(action).iter()).find_map(|chord| chord.parse().ok())
    }

    /// Whether `[rune.keys]` changes `action`: binds it, or takes one of its
    /// built-in chords away.
    pub(crate) fn customized(&self, action: Shortcut) -> bool {
        let mut lines = self.chord_lines().peekable();
        if lines.peek().is_none() {
            return false;
        }
        let id = command_id(action);
        let mut defaults = None;
        lines.any(|line| changes_action(action, &id, &mut defaults, line))
    }

    /// How many commands `[rune.keys]` changes.
    pub(crate) fn customized_count(&self) -> usize {
        let mut lines = self.chord_lines();
        if lines.next().is_none() {
            return 0;
        }
        let listed = crate::keys::COMMANDS.iter().filter(|c| c.listed);
        listed.filter(|c| self.customized(c.action)).count()
    }

    /// The `[rune.keys]` chord lines, as written, that bind `action`, or
    /// put one of its built-in chords to another use or none. Sequences
    /// are the file's own: no recorder writes or removes them.
    fn user_entries(&self, action: Shortcut) -> Vec<String> {
        let mut lines = self.chord_lines().peekable();
        if lines.peek().is_none() {
            return Vec::new();
        }
        let id = command_id(action);
        let mut defaults = None;
        lines
            .filter(|line| changes_action(action, &id, &mut defaults, *line))
            .map(|(chord, _)| chord.clone())
            .collect()
    }

    /// The `[rune.keys]` lines whose key is a single chord, not a sequence
    /// such as `ctrl+b>v`.
    fn chord_lines(&self) -> impl Iterator<Item = (&String, &String)> {
        (self.file.keys.iter()).filter(|(chord, _)| !chord.contains('>'))
    }

    /// A recorder's proposal for `action`: a chord, or `None` (Backspace)
    /// to take its shortcut away. A chord another command holds is not
    /// taken yet: the row asks first.
    pub(crate) fn record_key(
        &mut self,
        action: Shortcut,
        chord: Option<&rune::Shortcut>,
    ) -> Result<(), ShortcutError> {
        self.settings_ui.keyboard.conflict = None;
        let Some(chord) = chord else {
            let edits = self.release(action);
            return self.save_keys(edits);
        };
        let spelled = chord.to_string();
        if RESERVED.contains(&spelled.as_str()) {
            return Err(ShortcutError::Unsupported);
        }
        let owner = self.features.keys.owner_of(&spelled);
        if owner == Some(action) {
            return Ok(());
        }
        // One owner lookup: a command, or a plugin action which keeps its
        // chord even while its plugin is away.
        let owner = match owner {
            Some(owner) => command(owner).map_or_else(|| command_id(owner), |c| c.title.to_owned()),
            None => match self.features.keys.plugin_owner(&spelled) {
                Some((plugin, id)) => self.plugin_action_title(plugin, id),
                None => return self.rebind(action, &spelled),
            },
        };
        let chord = spelled;
        self.settings_ui.keyboard.conflict = Some(Conflict {
            action,
            chord,
            owner,
        });
        Err(ShortcutError::Conflict)
    }

    /// A plugin action's palette title, or its id and plugin while the
    /// plugin is not loaded.
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos")),
        allow(clippy::unused_self, reason = "plugins load on the desktop only")
    )]
    fn plugin_action_title(&self, plugin: &str, action: &str) -> String {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(found) = (self.plugins.actions.catalog.iter())
            .find(|found| found.plugin == plugin && found.id == action)
        {
            return found.title.clone();
        }
        format!("{action} ({plugin})")
    }

    /// Use New Shortcut: the chord moves from the command that had it.
    pub fn use_new_shortcut(&mut self) {
        let Some(conflict) = self.settings_ui.keyboard.conflict.take() else {
            return;
        };
        // A refusal has already said why.
        let _ = self.rebind(conflict.action, &conflict.chord);
    }

    /// Keep Previous Shortcut: nothing changes.
    pub fn keep_previous_shortcut(&mut self) {
        if let Some(conflict) = self.settings_ui.keyboard.conflict.take() {
            let recorders = &mut self.settings_ui.keyboard.recorders;
            recorders.remove(&command_id(conflict.action));
        }
    }

    /// Restore Default Shortcut: every `[rune.keys]` line about `action`
    /// goes, so its built-in chords answer again.
    pub fn restore_default_key(&mut self, action: Shortcut) {
        let edits = self
            .user_entries(action)
            .into_iter()
            .map(|chord| (chord, None));
        // A refusal has already said why.
        let _ = self.save_keys(edits.collect());
    }

    /// `chord` for `action` alone: its old chords let go, and any other
    /// spelling of `chord` replaced.
    fn rebind(&mut self, action: Shortcut, chord: &str) -> Result<(), ShortcutError> {
        let mut edits = self.release(action);
        let spellings = self.file.keys.keys().filter(|key| canonical(key) == chord);
        edits.extend(spellings.map(|key| (key.clone(), None)));
        edits.push((chord.to_owned(), Some(command_id(action))));
        self.save_keys(edits)
    }

    /// The edits that leave `action` with no chord: chord lines binding it
    /// go, and its built-in chords are bound to nothing. Its sequences stay.
    fn release(&self, action: Shortcut) -> Vec<KeyEdit> {
        let id = command_id(action);
        let mine = (self.chord_lines()).filter(|(_, name)| **name == id);
        let mut edits: Vec<KeyEdit> = mine.map(|(chord, _)| (chord.clone(), None)).collect();
        let defaults = command(action).map_or_default(crate::keys::Command::defaults);
        for chord in defaults {
            if self.features.keys.owner_of(&chord) == Some(action) {
                edits.push((chord, Some("none".to_owned())));
            }
        }
        edits
    }

    /// Save `edits` under `[rune.keys]` as one change, then take them in
    /// this window. A refused save changes nothing and says why.
    fn save_keys(&mut self, edits: Vec<KeyEdit>) -> Result<(), ShortcutError> {
        let path = (self.settings_ui.keyboard.path.clone())
            .or_else(|| (!cfg!(test)).then(phux_config_core::loader::config_path));
        if let Some(path) = path {
            let keys: Vec<_> = (edits.iter())
                .map(|(chord, name)| (format!("rune.keys.{chord}"), name.clone()))
                .collect();
            let written = (keys.iter()).map(|(key, name)| {
                let edit = name
                    .clone()
                    .map_or(Edit::Unset, |name| Edit::Set(toml::Value::String(name)));
                (key.as_str(), edit)
            });
            if let Err(err) = phux_config::settings::write_edits(&path, written.collect()) {
                self.say(
                    NoticeKind::Error,
                    format!("Couldn't save the shortcut: {err}"),
                );
                return Err(ShortcutError::Backend(err.to_string()));
            }
        }
        for (chord, name) in edits {
            match name {
                Some(name) => self.file.keys.chords.insert(chord, name),
                None => self.file.keys.chords.remove(&chord),
            };
        }
        self.reload_keys();
        // A chord can move between rows: each recorder starts again from
        // the keys as they now stand.
        self.settings_ui.keyboard.recorders.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{COMMANDS, Shortcut, canonical, command};

    fn window() -> Desk {
        crate::test_support::settings_window()
    }

    fn first_default(action: Shortcut) -> String {
        let chord = command(action).expect("a command row").chords()[0];
        canonical(&chord.accelerator())
    }

    #[test]
    fn untouched_settings_have_no_customized_shortcuts() {
        let desk = window();
        for entry in COMMANDS.iter().filter(|c| c.listed) {
            assert!(!desk.customized(entry.action), "{:?}", entry.action);
        }
        assert_eq!(desk.customized_count(), 0);
    }

    #[test]
    fn customized_counts_bindings_defaults_and_ignores_sequences() {
        let mut desk = window();
        let sequence = "ctrl+b>v";
        desk.file
            .keys
            .chords
            .insert(sequence.into(), "split-right".into());
        assert!(
            !desk.customized(Shortcut::SplitRight),
            "a sequence alone is not a changed shortcut"
        );
        assert_eq!(desk.customized_count(), 0);

        desk.file
            .keys
            .chords
            .insert("super+u".into(), "close-tab".into());
        assert!(desk.customized(Shortcut::CloseTab));
        assert_eq!(desk.customized_count(), 1);

        let taken = first_default(Shortcut::SplitRight);
        desk.file
            .keys
            .chords
            .insert(taken.clone(), "close-tab".into());
        assert!(
            desk.customized(Shortcut::SplitRight),
            "taking a built-in chord changes Split Right"
        );
        assert_eq!(desk.customized_count(), 2, "Close Tab and Split Right");

        let alias = taken.to_uppercase();
        desk.file.keys.chords.remove(&taken);
        desk.file.keys.chords.insert(alias.clone(), "none".into());
        assert!(
            desk.customized(Shortcut::SplitRight),
            "suppressing a default with another spelling is a change"
        );
        desk.restore_default_key(Shortcut::SplitRight);
        assert!(!desk.customized(Shortcut::SplitRight));
        assert_eq!(desk.file.keys.chords.get(&alias), None);
        assert_eq!(desk.file.keys.chords.get(&taken), None);
        assert_eq!(
            desk.file.keys.chords.get(sequence).map(String::as_str),
            Some("split-right"),
            "restore keeps sequences"
        );
        assert!(desk.customized(Shortcut::CloseTab));
        assert_eq!(desk.customized_count(), 1);

        desk.restore_default_key(Shortcut::CloseTab);
        assert!(!desk.customized(Shortcut::CloseTab));
        assert_eq!(desk.customized_count(), 0);
        assert_eq!(
            desk.file.keys.chords.get(sequence).map(String::as_str),
            Some("split-right"),
            "restore keeps sequences"
        );
    }
}

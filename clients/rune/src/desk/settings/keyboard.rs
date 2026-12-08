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

/// A recorded chord that another command already answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub action: Shortcut,
    /// The chord, as `[rune.keys]` spells it.
    pub chord: String,
    pub owner: Shortcut,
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
        !self.user_entries(action).is_empty()
    }

    /// How many commands `[rune.keys]` changes.
    pub(crate) fn customized_count(&self) -> usize {
        let listed = crate::keys::COMMANDS.iter().filter(|c| c.listed);
        listed.filter(|c| self.customized(c.action)).count()
    }

    /// The `[rune.keys]` lines, as written, that bind `action`, or put
    /// one of its built-in chords to another use or none.
    fn user_entries(&self, action: Shortcut) -> Vec<String> {
        let id = command_id(action);
        let defaults = command(action).map_or_default(crate::keys::Command::defaults);
        (self.file.keys.iter())
            .filter(|(chord, name)| **name == id || defaults.contains(&canonical(chord)))
            .map(|(chord, _)| chord.clone())
            .collect()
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
        match self.features.keys.owner_of(&spelled) {
            Some(owner) if owner == action => Ok(()),
            Some(owner) => {
                let chord = spelled;
                self.settings_ui.keyboard.conflict = Some(Conflict {
                    action,
                    chord,
                    owner,
                });
                Err(ShortcutError::Conflict)
            }
            None => self.rebind(action, &spelled),
        }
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

    /// The edits that leave `action` with no chord: lines binding it go,
    /// and its built-in chords are bound to nothing.
    fn release(&self, action: Shortcut) -> Vec<KeyEdit> {
        let id = command_id(action);
        let mine = (self.file.keys.iter()).filter(|(_, name)| **name == id);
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

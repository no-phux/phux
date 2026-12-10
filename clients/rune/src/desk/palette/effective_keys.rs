//! The window's effective bindings, never process-global default labels.
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::{Item, Mode, Target};

impl Desk {
    pub(super) fn effective_key_hints(&self, mut items: Vec<Item>) -> Vec<Item> {
        for item in &mut items {
            // Words about a row ("every chord") are not its chords.
            let keyed = item.detail.is_empty() || crate::palette::built_in_keys(item);
            if let Target::Action(action) = item.target
                && keyed
            {
                item.detail = if self.palette_mode == Mode::Essentials {
                    self.features.keys.hints(action)
                } else {
                    self.features.keys.hint(action)
                };
            }
        }
        items
    }

    pub(super) fn shortcut_catalog(&self) -> Vec<Item> {
        // Bare remains the unlisted easter egg; rebinding never invents a row.
        let actions = crate::keys::COMMANDS
            .iter()
            .filter(|c| c.action != Shortcut::Bare)
            .map(|c| c.action)
            .collect::<Vec<_>>();
        let mut items = crate::palette::action_items(&actions);
        for item in &mut items {
            if let Target::Action(action) = item.target {
                item.detail = self.features.keys.hints(action);
            }
        }
        items.retain(|item| !item.detail.is_empty());
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        items.extend(self.plugins.actions.items(&self.features.keys).filter(|item| {
            matches!(&item.target, Target::Extension(action, _) if !self.features.keys.plugin_hint(&action.plugin, &action.id).is_empty())
        }));
        items
    }
}

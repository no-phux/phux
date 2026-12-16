//! The window's effective bindings, never process-global default labels.
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::{Item, Mode, Target};

impl Desk {
    const fn offers_command(&self, action: Shortcut) -> bool {
        self.developer_mode || !crate::keys::developer_only(action)
    }

    pub(super) fn effective_key_hints(&self, mut items: Vec<Item>) -> Vec<Item> {
        items.retain(|item| !matches!(item.target, Target::Action(a) if !self.offers_command(a)));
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
        let mut items: Vec<_> = crate::keys::COMMANDS
            .iter()
            .filter(|c| c.action != Shortcut::Bare && self.offers_command(c.action))
            .map(|c| crate::palette::action_item(c, self.features.keys.hints(c.action)))
            .collect();
        items.retain(|item| !item.detail.is_empty());
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        items.extend(self.plugins.actions.items(&self.features.keys).filter(|item| {
            matches!(&item.target, Target::Extension(action, _) if !self.features.keys.plugin_hint(&action.plugin, &action.id).is_empty())
        }));
        items
    }
}

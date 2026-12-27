//! The window's effective bindings, never process-global default labels.
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::{Item, Target};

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
                item.detail = self.features.keys.hint(action);
            }
        }
        items
    }
}

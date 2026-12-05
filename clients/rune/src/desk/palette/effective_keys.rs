//! The window's effective bindings, never process-global default labels.
use crate::desk::Desk;
use crate::palette::{Item, Target};

impl Desk {
    pub(super) fn effective_key_hints(&self, mut items: Vec<Item>) -> Vec<Item> {
        for item in &mut items {
            if let Target::Action(action) = item.target {
                item.detail = self.features.keys.hint(action);
            }
        }
        items
    }

    pub(super) fn shortcut_catalog(&self) -> Vec<Item> {
        let actions = crate::keys::COMMANDS
            .iter()
            .map(|c| c.action)
            .collect::<Vec<_>>();
        self.effective_key_hints(crate::palette::action_items(&actions))
            .into_iter()
            .filter(|i| !i.detail.is_empty())
            .collect()
    }
}

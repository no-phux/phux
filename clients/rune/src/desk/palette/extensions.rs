//! The palette rows plugins and features add.

use crate::desk::Desk;
use crate::palette::Item;

impl Desk {
    /// Plugins' `[[actions]]` (desktop only), then each feature's own rows.
    pub(in crate::desk) fn extension_items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        items.extend(self.plugins.actions.items(&self.features.keys));
        items.extend(crate::features::palette(self));
        items
    }
}

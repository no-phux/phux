//! The registry's side of feature-owned native text fields: which feature
//! owns the focused one, and the calls the shell routes to it.

use std::collections::HashSet;

use rune::{KeyEvent, TextEdit, Tx};

use super::{ALL, Desk, NativeFieldOwner};

/// A feature-owned text field bound to a native `UITextInput` target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeField {
    feature: usize,
    owner: NativeFieldOwner,
}

impl NativeField {
    pub(crate) fn identity(&self) -> String {
        ALL[self.feature].native_field_identity(&self.owner)
    }

    pub(crate) fn label(&self) -> Option<&'static str> {
        ALL[self.feature].native_field_label(&self.owner)
    }

    pub(crate) fn multiline(&self) -> bool {
        ALL[self.feature].native_field_multiline(&self.owner)
    }

    pub(crate) fn edit<'a>(&self, desk: &'a Desk) -> Option<&'a TextEdit> {
        ALL[self.feature].native_field_edit(desk, &self.owner)
    }

    pub(crate) fn edit_mut<'a>(&self, desk: &'a mut Desk) -> Option<&'a mut TextEdit> {
        ALL[self.feature].native_field_edit_mut(desk, &self.owner)
    }

    pub(crate) fn cancel_composition(&self, desk: &mut Desk) {
        ALL[self.feature].native_field_cancel_composition(desk, &self.owner);
    }

    pub(crate) fn changed(&self, desk: &mut Desk, tx: &mut Tx) {
        ALL[self.feature].native_field_changed(desk, &self.owner, tx);
    }

    pub(crate) fn key(&self, desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
        ALL[self.feature].native_field_key(desk, &self.owner, event, tx)
    }
}

pub(crate) fn native_field_resolve(
    desk: &Desk,
    key: &str,
    connection: &str,
) -> Option<NativeField> {
    ALL.iter().enumerate().find_map(|(feature, item)| {
        item.native_field_resolve(desk, key, connection)
            .map(|owner| NativeField { feature, owner })
    })
}

pub(crate) fn native_field_active(desk: &Desk, connection: &str) -> Option<NativeField> {
    ALL.iter().enumerate().find_map(|(feature, item)| {
        item.native_field_active(desk, connection)
            .map(|owner| NativeField { feature, owner })
    })
}

pub(crate) fn native_field_focused(desk: &Desk) -> bool {
    ALL.iter().any(|feature| feature.native_field_focused(desk))
}

pub(crate) fn admit_phone_navigation(desk: &mut Desk) -> bool {
    ALL.iter()
        .any(|feature| feature.admit_phone_navigation(desk))
}

pub(crate) fn native_field_blur(desk: &mut Desk) {
    for feature in ALL {
        feature.native_field_blur(desk);
    }
}

pub(crate) fn native_field_needs_retire_unmounted(desk: &Desk, mounted: &HashSet<String>) -> bool {
    ALL.iter()
        .any(|feature| feature.native_field_needs_retire_unmounted(desk, mounted))
}

pub(crate) fn native_field_retire_unmounted(desk: &mut Desk, mounted: &HashSet<String>) -> bool {
    ALL.iter().fold(false, |retired, feature| {
        feature.native_field_retire_unmounted(desk, mounted) | retired
    })
}

pub(crate) fn native_field_focus_target(
    desk: &Desk,
    mounted: &HashSet<String>,
    focused: Option<&str>,
) -> Option<&'static str> {
    ALL.iter()
        .find_map(|feature| feature.native_field_focus_target(desk, mounted, focused))
}

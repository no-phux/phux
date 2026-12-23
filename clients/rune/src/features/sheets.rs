use super::{ALL, Desk, El, Feature, KeyEvent, Shortcut, Tokens, Tx};

/// The feature whose sheet is open: one at a time, the first listed.
fn sheet_owner(desk: &Desk) -> Option<&'static dyn Feature> {
    ALL.iter().copied().find(|feature| feature.sheet_open(desk))
}

pub(crate) fn sheet_open(desk: &Desk) -> bool {
    sheet_owner(desk).is_some()
}

pub(crate) fn sheet(desk: &Desk, t: &Tokens) -> Option<El> {
    sheet_owner(desk)?.sheet(desk, t)
}

pub(crate) fn sheet_key(desk: &mut Desk, event: &KeyEvent, action: Option<Shortcut>, tx: &mut Tx) {
    if let Some(feature) = sheet_owner(desk) {
        feature.sheet_key(desk, event, action, tx);
    }
}

pub(crate) fn sheet_command(desk: &mut Desk, action: Shortcut, tx: &mut Tx) {
    if let Some(feature) = sheet_owner(desk) {
        feature.sheet_command(desk, action, tx);
    }
}

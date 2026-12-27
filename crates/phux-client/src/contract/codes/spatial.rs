//! The refusal codes only the spatial edits (`insert-pane`, `move-pane`,
//! `swap-pane`) report.

/// `ratio` was not finite and strictly inside `(0, 1)`.
pub(crate) const INVALID_RATIO: &str = "invalid_ratio";
/// A selector matched no pane.
pub(crate) const SELECTOR_MISS: &str = "selector_miss";
/// Two selectors resolved to the same pane.
pub const SAME_PANE: &str = "same_pane";
/// The panes of a same-session edit live in different sessions.
pub(crate) const CROSS_SESSION: &str = "cross_session";
/// A resolved pane has no session in the snapshot.
pub(crate) const UNKNOWN_TERMINAL_SESSION: &str = "unknown_terminal_session";
/// The session has no persisted layout.
pub(crate) const LAYOUT_MISSING: &str = "layout_missing";
/// A selected pane is not in the persisted layout.
pub(crate) const PANE_NOT_IN_LAYOUT: &str = "pane_not_in_layout";
/// The pane being inserted is already in the layout.
pub(crate) const PANE_ALREADY_IN_LAYOUT: &str = "pane_already_in_layout";
/// The server refused the ownership move.
pub(crate) const MOVE_REFUSED: &str = "move_refused";
/// The destination layout did not publish.
pub(crate) const DESTINATION_LAYOUT_FAILED: &str = "destination_layout_failed";
/// A slot tab edit named a pane that is no tab.
pub(crate) const NOT_A_TAB: &str = "not_a_tab";
/// The server does not keep slot tabs (`features_ext.SLOT_TABS`).
pub(crate) const SLOT_TABS_UNSUPPORTED: &str = "slot_tabs_unsupported";

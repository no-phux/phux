//! The element keys that name one thing among many: a row for a resource,
//! a session's header, a tab at an index. Views key their elements with
//! these, and the desk and tests find them with the same functions, so a
//! key is spelled once and two surfaces never share one by accident (the
//! sidebar's row for a pane and the pane's card are different elements).

use phux_protocol::ids::{ResourceId, SessionKey};

/// The sidebar's one selection, which slides from row to row.
pub(crate) const SIDEBAR_SELECTION: &str = "sidebar-selection";

/// The sidebar's row led by `id`.
pub(crate) fn sidebar_row(id: &ResourceId) -> String {
    format!("{SIDEBAR_ROW}{id}")
}

const SIDEBAR_ROW: &str = "sidebar-row-";

/// Whether `key` is one of the sidebar's rows.
#[cfg(test)]
pub(crate) fn is_sidebar_row(key: &str) -> bool {
    key.starts_with(SIDEBAR_ROW)
}

/// A split row's inline member for pane `id`.
pub(crate) fn sidebar_member(id: &ResourceId) -> String {
    format!("sidebar-member-{id}")
}

/// The card a pane draws in the window's layout.
pub(crate) fn pane_card(id: &ResourceId) -> String {
    format!("pane-{id}")
}

/// A split pane's title row, over its card's content.
pub(crate) fn pane_header(id: &ResourceId) -> String {
    format!("pane-header-{id}")
}

/// Local session `id`'s header in the sidebar, or the row it merges into.
pub(crate) fn session_header(id: u32) -> String {
    format!("session-{id}")
}

/// The press that opens local session `id`: its heading's name.
pub(crate) fn select_session(id: u32) -> String {
    format!("select-session-{id}")
}

/// A satellite session's header, by its place in the sidebar's model.
pub(crate) fn satellite_header(index: usize) -> String {
    format!("satellite-session-{index}")
}

/// A satellite session's heading, by its place in the sidebar's model.
pub(crate) fn select_satellite(index: usize) -> String {
    format!("select-satellite-{index}")
}

/// A session header's new-terminal control.
pub(crate) fn session_new_terminal(key: SessionKey) -> String {
    format!("session-new-{key}")
}

/// A session's close control.
pub(crate) fn session_close(key: SessionKey) -> String {
    format!("session-close-{key}")
}

/// The fold of the sidebar group at `path`.
pub(crate) fn fold(path: &str) -> String {
    format!("fold-{path}")
}

/// The heading of the sidebar group at `path`.
pub(crate) fn group(path: &str) -> String {
    format!("group-{path}")
}

/// Machine `label`'s heading in the sidebar.
pub(crate) fn host(label: &str) -> String {
    format!("host-{label}")
}

/// The tab strip's tab at `index`.
pub(crate) fn tab(index: usize) -> String {
    format!("tab-{index}")
}

/// The slot that holds tab `id` in the strip: its identity, whatever its
/// place, around the tab addressed by its place.
pub(crate) fn tab_slot(id: &[u8; 16]) -> String {
    format!("tab-slot-{}", crate::num::hex(id))
}

/// The hairline before tab `id` in the strip.
pub(crate) fn tab_divider(id: &[u8; 16]) -> String {
    format!("tab-divider-{}", crate::num::hex(id))
}

/// The close control of the tab at `index`.
pub(crate) fn tab_close(index: usize) -> String {
    format!("tab-close-{index}")
}

/// The palette's row at `index` among its results.
pub(crate) fn palette_row(index: usize) -> String {
    format!("palette-row-{index}")
}

/// The title of the palette's row at `index`.
pub(crate) fn palette_title(index: usize) -> String {
    format!("palette-title-{index}")
}

/// The check slot of the palette's row at `index`.
pub(crate) fn palette_check(index: usize) -> String {
    format!("palette-check-{index}")
}

/// The palette's section heading over the row at `at`.
pub(crate) fn palette_section(at: usize) -> String {
    format!("palette-section-{at}")
}

/// The phone's tab at `index`, in its top bar's strip.
pub(crate) fn phone_tab(index: usize) -> String {
    format!("phone-tab-{index}")
}

/// Pane `index` of the split tab on screen, in the phone's pane strip.
pub(crate) fn phone_pane_chip(index: usize) -> String {
    format!("phone-pane-chip-{index}")
}

/// Local session `id`'s whole section on the phone's Sessions page: its
/// header and the card of its panes.
pub(crate) fn phone_session_section(id: u32) -> String {
    format!("phone-session-section-{id}")
}

/// Local session `id`'s header on the phone's Sessions page: the press
/// that folds it, or opens it where it has nothing to fold.
pub(crate) fn phone_session(id: u32) -> String {
    format!("phone-session-{id}")
}

/// Pane `id`'s row on the phone's Sessions page: in its session's card,
/// or in the Needs you band, which lists it a second time.
pub(crate) fn phone_pane(id: &ResourceId, needs_you: bool) -> String {
    if needs_you {
        format!("phone-needs-you-pane-{id}")
    } else {
        format!("phone-session-pane-{id}")
    }
}

/// Machine `label`'s heading on the phone's Sessions page.
pub(crate) fn phone_host(label: &str) -> String {
    format!("phone-sessions-host-{label}")
}

/// The heading of the phone's outline group at `path`.
pub(crate) fn phone_group(path: &str) -> String {
    format!("phone-group-{path}")
}

/// Another machine's session `session` on the phone's Sessions page.
/// `machine` is `None` for this computer; the pair is encoded whole, so
/// `a`/`b-c` and `a-b`/`c` never share a key.
pub(crate) fn phone_remote(machine: Option<&str>, session: &str) -> String {
    format!(
        "phone-remote-{}",
        serde_json::to_string(&(machine, session)).unwrap_or_default()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sidebar_row_and_its_pane_card_never_share_a_key() {
        let id = ResourceId::local(1);
        assert_ne!(sidebar_row(&id), pane_card(&id));
        assert!(is_sidebar_row(&sidebar_row(&id)));
        assert!(!is_sidebar_row(&pane_card(&id)));
        assert!(!is_sidebar_row(&sidebar_member(&id)));
    }

    #[test]
    fn a_remote_row_keeps_its_machine_and_session_apart() {
        assert_ne!(
            phone_remote(Some("a"), "b-c"),
            phone_remote(Some("a-b"), "c")
        );
        assert_ne!(
            phone_remote(None, "work"),
            phone_remote(Some(crate::machines::LOCAL), "work")
        );
    }

    #[test]
    fn a_satellite_header_never_takes_a_local_sessions_key() {
        assert_ne!(satellite_header(0), session_header(0));
        assert_ne!(select_satellite(0), select_session(0));
    }
}

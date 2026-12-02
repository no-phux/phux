//! The element keys that name one thing among many: a row for a resource,
//! a session's header, a tab at an index. Views key their elements with
//! these, and the desk and tests find them with the same functions, so a
//! key is spelled once and two surfaces never share one by accident (the
//! sidebar's row for a pane and the pane's card are different elements).

use phux_protocol::ids::{ResourceId, SessionKey};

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
    fn a_satellite_header_never_takes_a_local_sessions_key() {
        assert_ne!(satellite_header(0), session_header(0));
        assert_ne!(select_satellite(0), select_session(0));
    }
}

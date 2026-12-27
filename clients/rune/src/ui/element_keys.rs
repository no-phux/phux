//! The element keys that name one thing among many: a row for a resource,
//! a session's header, a tab at an index. Views key their elements with
//! these, and the desk and tests find them with the same functions, so a
//! key is spelled once and two surfaces never share one by accident (the
//! sidebar's row for a pane and the pane's card are different elements).

use phux_protocol::ids::ResourceId;

/// The card a pane draws in the window's layout.
pub(crate) fn pane_card(id: &ResourceId) -> String {
    format!("pane-{id}")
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
}

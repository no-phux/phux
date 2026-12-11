//! Window (tab) names in the chrome: a user-given name as is, an
//! auto-numbered one replaced by what its focused pane is showing.

use super::{HashMap, PaneSlot, ResourceId};

/// A name [`crate::layout::ArrangementDoc::default_group_name`] handed out
/// (a bare integer): it would read as a second, disagreeing index, so the
/// tab prefers context.
pub(in crate::attach) fn auto_named(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())
}

/// The last path component of `cwd`, `~` for the home directory, `None`
/// for an empty path.
pub(in crate::attach) fn cwd_basename(cwd: &str) -> Option<String> {
    let trimmed = cwd.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if std::env::var_os("HOME").is_some_and(|home| home == trimmed) {
        return Some("~".to_owned());
    }
    trimmed
        .rsplit('/')
        .next()
        .filter(|base| !base.is_empty())
        .map(ToOwned::to_owned)
}

/// A window's name in the chrome: a user-given name as is; an auto-numbered
/// one prefers the focused pane's agent, then its shared pane label. The
/// focused pane's icon (`phux_config::pane_icon`) goes in front.
pub(in crate::attach) fn display_window_name(
    name: &str,
    focus: Option<&ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
    agent_meta: &HashMap<ResourceId, phux_client::agent_meta::AgentRecord>,
) -> String {
    let slot = focus.and_then(|fid| panes.get(fid));
    let label = window_label(name, focus, slot, agent_meta);
    match slot {
        Some(slot) => phux_config::pane_icon::with_icon(
            label,
            slot.program_icon.as_deref(),
            slot.foreground.as_deref(),
            slot.cwd.as_deref(),
        ),
        None => label,
    }
}

/// [`display_window_name`] before the focused pane's icon.
fn window_label(
    name: &str,
    focus: Option<&ResourceId>,
    slot: Option<&PaneSlot>,
    agent_meta: &HashMap<ResourceId, phux_client::agent_meta::AgentRecord>,
) -> String {
    if !auto_named(name) {
        return name.to_owned();
    }
    slot.and_then(|slot| slot.user_title.clone())
        .or_else(|| {
            focus
                .and_then(|fid| agent_meta.get(fid))
                .map(|record| record.name.clone())
        })
        .or_else(|| slot.and_then(PaneSlot::display_label))
        .unwrap_or_else(|| name.to_owned())
}

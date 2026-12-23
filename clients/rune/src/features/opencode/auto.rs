//! Opening OpenCode in a shown terminal switches to its native timeline when
//! the auto-view lab is on. Each conversation flips once: choosing Terminal
//! by hand keeps the shell in front, and a conversation already listed in
//! the background never steals focus when that terminal later appears.

use phux_config_core::labs::{OPENCODE_AUTO_VIEW, OPENCODE_TIMELINE};
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;

/// Record the window's first look at every listed conversation and, when both
/// OpenCode labs are on, switch the shown terminal to a newly arrived one.
/// True when the window moved.
pub(super) fn flip(desk: &mut Desk) -> bool {
    let listed: Vec<(ResourceId, Option<ResourceId>, String)> = {
        let Some(topology) = desk.connection.topology.as_ref() else {
            return false;
        };
        topology
            .agent_sessions
            .iter()
            .filter_map(|agent| {
                Some((
                    agent.id.clone(),
                    agent.parent.clone(),
                    super::native_id(agent)?.to_owned(),
                ))
            })
            .collect()
    };
    let unseen: Vec<(ResourceId, Option<ResourceId>, String)> = listed
        .iter()
        .filter(|(id, _, native)| {
            !desk
                .features
                .opencode
                .auto_seen
                .contains(&(id.clone(), native.clone()))
        })
        .cloned()
        .collect();
    if unseen.is_empty() {
        return false;
    }
    desk.features
        .opencode
        .auto_seen
        .extend(listed.into_iter().map(|(id, _, native)| (id, native)));
    if !desk.labs.enabled(OPENCODE_TIMELINE)
        || !desk.labs.enabled(OPENCODE_AUTO_VIEW)
        || desk.phone_page().is_some()
    {
        return false;
    }
    let Some(shown) = desk.shown_resource().cloned() else {
        return false;
    };
    if desk
        .connection
        .topology
        .as_ref()
        .is_none_or(|topology| topology.pane(&shown).is_none())
    {
        return false;
    }
    let fresh: Vec<(ResourceId, String)> = unseen
        .into_iter()
        .filter(|(_, parent, _)| parent.as_ref() == Some(&shown))
        .map(|(id, _, native)| (id, native))
        .filter(|(id, _)| super::entry::available(desk, &shown, id))
        .collect();
    if fresh.is_empty() {
        return false;
    }
    // Prefer the conversation the pane switch would open, but a newly listed
    // one wins over an already handled conversation on the same terminal.
    let current = super::entry::current(desk, &shown).map(|(id, _)| id.clone());
    let chosen = current
        .filter(|id| fresh.iter().any(|(fresh, _)| fresh == id))
        .unwrap_or_else(|| fresh[0].0.clone());
    let Some(session) = desk.session_of_terminal(&shown) else {
        return false;
    };
    if desk.phone.is_some() {
        desk.phone_pick_pane(&chosen, &session);
    } else {
        desk.show(&chosen, &session);
    }
    true
}

//! Sessions lists conversations directly. The terminal also offers a
//! short path back to the conversation just left, or its only companion.

use phux_client_core::layout::LayoutNode;
use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_config_core::rune::TitleBar;
use phux_protocol::ids::ResourceId;
use rune::{El, text};

use crate::desk::Desk;
use crate::ui::tokens::Paint;
use crate::ui::{Tokens, pane_mode, pressable};

fn available(desk: &Desk, parent: &ResourceId, id: &ResourceId) -> bool {
    let Some(session) = session_name(desk, parent) else {
        return false;
    };
    !session.is_empty() && desk.same_workspace(parent, id) && desk.shows_resource(id, session)
}

fn session_name<'a>(desk: &'a Desk, parent: &'a ResourceId) -> Option<&'a str> {
    let topology = desk.connection.topology.as_ref()?;
    let pane = topology.pane(parent)?;
    Some(match parent.host() {
        Some(host) => host.as_str(),
        None => topology.session(pane.session_id)?.name.as_str(),
    })
}

fn current<'a>(desk: &'a Desk, parent: &ResourceId) -> Option<(&'a ResourceId, &'a str)> {
    if !desk.labs.enabled(OPENCODE_TIMELINE) {
        return None;
    }
    let topology = desk.connection.topology.as_ref()?;
    let mut matches = topology
        .agent_sessions
        .iter()
        .filter(|agent| agent.parent.as_ref() == Some(parent))
        .filter_map(|agent| Some((&agent.id, super::native_id(agent)?)))
        .filter(|(id, _)| available(desk, parent, id))
        .peekable();
    let first = matches.next()?;
    // Focus may have visited other splits. Only a conversation actually
    // visited on this terminal can disambiguate its live siblings.
    if matches.peek().is_none() {
        return Some(first);
    }
    let recent = &desk.connection.tabs.recent;
    std::iter::once(first)
        .chain(matches)
        .filter_map(|pair| {
            recent
                .iter()
                .rposition(|seen| seen == pair.0)
                .map(|i| (i, pair))
        })
        .max_by_key(|(i, _)| *i)
        .map(|(_, id)| id)
}

pub(super) const fn pane_header(desk: &Desk) -> bool {
    desk.phone.is_none()
        && (desk.connection.zoomed.is_some()
            || matches!(desk.connection.layout, Some(LayoutNode::Split { .. })))
}

fn in_bar(desk: &Desk) -> bool {
    desk.has_desktop_toolbar() && desk.title_bar() == TitleBar::Shown && !pane_header(desk)
}

pub(super) fn switch(desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.phone.is_none() && !in_bar(desk) {
        return None;
    }
    let shown = desk.shown_resource()?;
    if desk.phone.is_none() && super::shows(desk, shown) {
        return open_terminal(desk, shown, t);
    }
    conversation(desk, shown, t)
}

pub(super) fn in_title_bar(desk: &Desk, id: &ResourceId) -> bool {
    in_bar(desk) && desk.shown_resource() == Some(id)
}

/// Each split owns its switch. A lone terminal without a permanent toolbar
/// keeps a return path even with the sidebar folded or in a bare window.
pub(super) fn local(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    if desk.phone.is_some() || in_bar(desk) || desk.held_switch().is_some() {
        return None;
    }
    if super::shows(desk, id) {
        return open_terminal(desk, id, t);
    }
    conversation(desk, id, t)
}

pub(super) fn pane_switch(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    desk.phone.as_ref()?;
    open_terminal(desk, id, t)
}

fn suffix(desk: &Desk, id: &ResourceId) -> String {
    if desk.shown_resource() == Some(id) {
        String::new()
    } else {
        format!("-{id}")
    }
}

/// A press may outlive its tab or even the connection that drew the pane.
fn still_visible(desk: &Desk, source: &ResourceId, epoch: u64) -> bool {
    if desk.connection_epoch() != epoch || desk.held_switch().is_some() {
        return false;
    }
    desk.shown_resource() == Some(source)
        || (pane_header(desk)
            && desk
                .connection
                .layout
                .as_ref()
                .is_some_and(|tree| tree.contains(source)))
}

fn open_terminal(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let (parent, native) = desk.companion(id)?;
    let (terminal, native) = (parent.clone(), native.to_owned());
    desk.session_of_terminal(&terminal)?;
    let source = id.clone();
    let epoch = desk.connection_epoch();
    let suffix = suffix(desk, id);
    let action = pressable(format!("opencode-open-terminal{suffix}"), t)
        .focusable(true)
        .label("Back to terminal")
        .help("Show the shell for this conversation")
        .on_press(move |d: &mut Desk| {
            if still_visible(d, &source, epoch)
                && d.companion(&source) == Some((&terminal, native.as_str()))
                && let Some(session) = d.session_of_terminal(&terminal)
            {
                d.show(&terminal, &session);
            }
        });
    Some(pane_mode(true, desk, pane_header(desk), action, &suffix, t))
}

fn conversation(desk: &Desk, parent: &ResourceId, t: &Tokens) -> Option<El> {
    let (id, native) = current(desk, parent)?;
    let suffix = suffix(desk, parent);
    let epoch = desk.connection_epoch();
    let (id, parent, native) = (id.clone(), parent.clone(), native.to_owned());
    let action = pressable(format!("opencode-entry{suffix}"), t)
        .focusable(true)
        .label("OpenCode conversation")
        .help("Show the native OpenCode conversation")
        .on_press(move |d: &mut Desk| {
            if still_visible(d, &parent, epoch)
                && current(d, &parent) == Some((&id, native.as_str()))
                && let Some(target) = d.addressable_of(&id)
            {
                d.show(&target.id, &target.session);
            }
        });
    Some(pane_mode(
        false,
        desk,
        pane_header(desk),
        action,
        &suffix,
        t,
    ))
}

fn guidance(desk: &Desk) -> Option<&'static str> {
    let topology = desk.connection.topology.as_ref()?;
    let query = desk.phone.as_ref().map_or("", |p| p.query.text.trim());
    let searching = query.eq_ignore_ascii_case(super::PROVIDER);
    if !desk.labs.enabled(OPENCODE_TIMELINE) {
        return searching
            .then_some("OpenCode is off. Turn on OpenCode timeline in Settings → Labs.");
    }
    if super::launch::launchable(desk) || (!query.is_empty() && !searching) {
        return None;
    }
    let mut waiting = searching
        || desk
            .shown_resource()
            .is_some_and(|id| desk.activities.agent_kind(id) == Some(super::PROVIDER));
    for agent in &topology.agent_sessions {
        if super::native_id(agent).is_some() {
            return None;
        }
        waiting |= agent.provider.as_deref() == Some(super::PROVIDER);
    }
    waiting.then_some("Open a conversation on this host with @phux/opencode to see it here.")
}

pub(super) fn action(desk: &Desk, t: &Tokens) -> Option<El> {
    let words = guidance(desk)?;
    Some(
        text(words)
            .key("opencode-setup")
            .role("status")
            .font(t.phone.body)
            .color(t.roles.text.dim.paint())
            .wrap_anywhere(),
    )
}

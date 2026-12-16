//! Sessions lists conversations directly. The terminal also offers a
//! short path back to the conversation just left, or its only companion.

use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_config_core::rune::TitleBar;
use phux_protocol::ids::ResourceId;
use rune::{El, text};
use rune_kit::ButtonVariant;

use crate::desk::Desk;
use crate::ui::tokens::Paint;
use crate::ui::{Size, Tokens, button};

fn current(desk: &Desk) -> Option<&ResourceId> {
    let parent = desk.shown_resource()?;
    let topology = desk.connection.topology.as_ref()?;
    let mut matches = topology
        .agent_sessions
        .iter()
        .filter(|agent| agent.parent.as_ref() == Some(parent) && super::native_id(agent).is_some())
        .map(|agent| &agent.id)
        .peekable();
    let first = matches.next()?;
    // Never guess among siblings. Only the immediately preceding pane
    // disambiguates a return, and it must still be a live match above.
    if matches.peek().is_none() {
        return Some(first);
    }
    let previous = desk.connection.tabs.recent.last()?;
    std::iter::once(first)
        .chain(matches)
        .find(|id| *id == previous)
}

fn in_bar(desk: &Desk) -> bool {
    desk.phone.is_none() && desk.settings.title_bar == TitleBar::Shown
}

pub(super) fn switch(desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.phone.is_some() {
        return conversation(desk, t);
    }
    if !in_bar(desk) {
        return None;
    }
    let shown = desk.shown_resource()?;
    if super::shows(desk, shown) {
        return open_terminal(desk, shown, Size::SMALL, t);
    }
    conversation(desk, t)
}

pub(super) fn in_title_bar(desk: &Desk, id: &ResourceId) -> bool {
    in_bar(desk) && desk.shown_resource() == Some(id)
}

/// Unfocused splits and windows without a permanent bar keep the switch
/// inside the pane. The focused conversation has just one switch.
pub(super) fn pane_switch(desk: &Desk, id: &ResourceId, size: Size, t: &Tokens) -> Option<El> {
    if in_title_bar(desk, id) {
        return None;
    }
    open_terminal(desk, id, size, t)
}

fn parent(desk: &Desk, id: &ResourceId) -> Option<ResourceId> {
    let topology = desk.connection.topology.as_ref()?;
    let agent = topology.agent_sessions.iter().find(|a| &a.id == id)?;
    super::native_id(agent)?;
    agent.parent.clone()
}

fn open_terminal(desk: &Desk, id: &ResourceId, size: Size, t: &Tokens) -> Option<El> {
    let terminal = parent(desk, id)?;
    desk.session_of_terminal(&terminal)?;
    let source = id.clone();
    Some(
        button(
            "opencode-open-terminal",
            "Terminal",
            ButtonVariant::Outline,
            size.touch(desk.phone.is_some()),
            t,
        )
        .label("Back to terminal")
        .radius(t.radius.lg)
        .on_press(move |d: &mut Desk| {
            if parent(d, &source).as_ref() == Some(&terminal)
                && let Some(session) = d.session_of_terminal(&terminal)
            {
                d.show(&terminal, &session);
            }
        }),
    )
}

fn conversation(desk: &Desk, t: &Tokens) -> Option<El> {
    if !desk.labs.enabled(OPENCODE_TIMELINE) {
        return None;
    }
    let entry = desk.addressable_of(current(desk)?)?;
    let size = Size::SMALL.touch(desk.phone.is_some());
    Some(
        button(
            "opencode-entry",
            "OpenCode",
            ButtonVariant::Outline,
            size,
            t,
        )
        .label("OpenCode conversation")
        .radius(t.radius.lg)
        .on_press(move |d: &mut Desk| {
            if current(d) == Some(&entry.id)
                && let Some(target) = d.addressable_of(&entry.id)
                && target.agent == entry.agent
            {
                d.show(&target.id, &target.session);
            }
        }),
    )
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
    if desk.phone.is_none()
        && !in_bar(desk)
        && let Some(button) = conversation(desk, t)
    {
        return Some(button);
    }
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

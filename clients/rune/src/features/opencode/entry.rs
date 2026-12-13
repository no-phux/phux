//! An explicit first-use choice and a shortcut back from the parent terminal.

use phux_config_core::labs::{Lab, OPENCODE_TIMELINE, lab};
use phux_protocol::ids::ResourceId;
use rune::{El, text};
use rune_kit::ButtonVariant;

use crate::desk::Desk;
use crate::ui::tokens::Paint;
use crate::ui::{Size, Tokens, button};

/// Never guess between conversations sharing a terminal.
fn current(desk: &Desk) -> Option<ResourceId> {
    let parent = desk.shown_resource()?;
    let topology = desk.connection.topology.as_ref()?;
    let mut matches = topology
        .agent_sessions
        .iter()
        .filter(|agent| agent.parent.as_ref() == Some(parent) && super::native_id(agent).is_some());
    let first = matches.next()?;
    matches.next().is_none().then(|| first.id.clone())
}

/// The inverse of the timeline's Open terminal action. Never redirect a
/// tap to a different conversation if the host changed under the finger.
pub(super) fn return_to_conversation(desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.phone.is_none() || desk.labs.get(OPENCODE_TIMELINE) != Some(true) {
        return None;
    }
    let id = current(desk)?;
    desk.addressable_of(&id)?;
    Some(
        button(
            "opencode-return",
            "OpenCode",
            ButtonVariant::Outline,
            Size::SMALL.touch(true),
            t,
        )
        .label("OpenCode conversation")
        .radius(t.radius.lg)
        .on_press(move |d: &mut Desk| {
            if d.labs.get(OPENCODE_TIMELINE) == Some(true)
                && current(d).as_ref() == Some(&id)
                && let Some(entry) = d.addressable_of(&id)
            {
                d.show(&entry.id, &entry.session);
            }
        }),
    )
}

fn open(desk: &mut Desk, lab: &'static Lab) {
    if desk.labs.get(lab.id).is_none() {
        desk.refresh_labs();
        if desk.labs.get(lab.id).is_none() {
            desk.set_lab(lab, true);
        }
    }
    let Some(entry) = current(desk).and_then(|id| desk.addressable_of(&id)) else {
        return;
    };
    if desk.phone.is_some() {
        desk.phone_pick_pane(&entry.id, &entry.session);
    } else {
        desk.show(&entry.id, &entry.session);
    }
}

fn hint(words: &'static str, t: &Tokens) -> El {
    text(words)
        .key("opencode-setup")
        .role("status")
        .font(t.phone.body)
        .color(t.roles.text.dim.paint())
        .wrap_anywhere()
}

fn search_result(desk: &Desk, lab: &'static Lab, t: &Tokens) -> Option<El> {
    if desk.labs.get(lab.id) == Some(false) {
        return Some(hint(
            "OpenCode is off. Turn on OpenCode timeline in Settings → Labs.",
            t,
        ));
    }
    if !eligible(desk) {
        // A launchable server offers New just below; the companion-only
        // setup text would contradict it.
        if super::launch::launchable(desk) {
            return None;
        }
        return Some(hint(
            "On the connected computer, open a conversation in a phux pane with the @phux/opencode companion enabled. Then return to Sessions.",
            t,
        ));
    }
    // Once enabled, the actual matching rows are the search results.
    (!desk.lab_on(lab)).then(|| shortcut(desk, lab, "Enable OpenCode", t))
}

fn eligible(desk: &Desk) -> bool {
    desk.connection.topology.as_ref().is_some_and(|topology| {
        topology
            .agent_sessions
            .iter()
            .any(|a| super::native_id(a).is_some())
    })
}

fn shortcut(desk: &Desk, lab: &'static Lab, label: &'static str, t: &Tokens) -> El {
    let size = Size::SMALL.touch(desk.phone.is_some());
    button("opencode-entry", label, ButtonVariant::Outline, size, t)
        .on_press(move |d: &mut Desk| open(d, lab))
}

pub(super) fn action(desk: &Desk, t: &Tokens) -> Option<El> {
    let lab = lab(OPENCODE_TIMELINE)?;
    let query = desk.phone.as_ref().map_or("", |p| p.query.text.trim());
    if !query.is_empty() {
        desk.connection.topology.as_ref()?;
        return query
            .eq_ignore_ascii_case(super::PROVIDER)
            .then(|| search_result(desk, lab, t))
            .flatten();
    }
    match desk.labs.get(lab.id) {
        Some(true) => current(desk).map(|_| shortcut(desk, lab, "OpenCode timeline", t)),
        None if eligible(desk) => Some(shortcut(desk, lab, "Enable OpenCode", t)),
        _ => None,
    }
}

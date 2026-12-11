//! An explicit first-use choice and a shortcut back from the parent terminal.

use phux_config_core::labs::{OPENCODE_TIMELINE, lab};
use phux_protocol::ids::ResourceId;
use rune::El;
use rune_kit::ButtonVariant;

use crate::desk::Desk;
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

pub(super) fn action(desk: &Desk, t: &Tokens) -> Option<El> {
    let lab = lab(OPENCODE_TIMELINE)?;
    let label = match desk.labs.get(lab.id) {
        Some(false) => return None,
        Some(true) => {
            current(desk)?;
            "OpenCode timeline"
        }
        None => {
            let topology = desk.connection.topology.as_ref()?;
            if !topology
                .agent_sessions
                .iter()
                .any(|a| super::native_id(a).is_some())
            {
                return None;
            }
            "Enable OpenCode"
        }
    };
    let size = Size::SMALL.touch(desk.phone.is_some());
    Some(
        button("opencode-entry", label, ButtonVariant::Outline, size, t).on_press(
            move |d: &mut Desk| {
                if d.labs.get(lab.id).is_none() {
                    d.refresh_labs();
                    if d.labs.get(lab.id).is_none() {
                        d.set_lab(lab, true);
                    }
                }
                if let Some(entry) = current(d).and_then(|id| d.addressable_of(&id)) {
                    if d.phone.is_some() {
                        d.phone_pick_pane(&entry.id, &entry.session);
                    } else {
                        d.show(&entry.id, &entry.session);
                    }
                }
            },
        ),
    )
}

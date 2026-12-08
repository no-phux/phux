//! One tap between a terminal and its bypane companion. This is navigation
//! only: the terminal title never grants input or changes server focus.

use phux_client_runtime::control::{PaneDescriptor, Topology};
use phux_config_core::labs::BYPANE_COMPANION;
use phux_protocol::ids::ResourceId;
use rune::El;

use super::{Desk, Look, floating_round, icons};

pub(super) fn button(desk: &Desk, look: &Look) -> Option<El> {
    let (pane, returning) = current_target(desk)?;
    let target = pane.terminal_id.clone();
    let (name, icon, symbol) = if returning {
        ("Back to originating pane", &icons::PROMPT, "terminal")
    } else {
        ("Open bypane companion", &icons::DOCUMENT, "doc.text")
    };
    Some(
        floating_round(desk, "phone-companion", name, icon, symbol, None, look).on_press(
            move |desk: &mut Desk| {
                // Resolve again on activation; a moved or closed pane is not
                // a reason to select some other terminal.
                let Some((pane, back)) = current_target(desk) else {
                    return;
                };
                if pane.terminal_id == target && back == returning {
                    let session = pane.session_name.clone();
                    desk.show(&target, &session);
                }
            },
        ),
    )
}

fn current_target(desk: &Desk) -> Option<(&PaneDescriptor, bool)> {
    if !desk.labs.enabled(BYPANE_COMPANION) {
        return None;
    }
    target(desk.connection.topology.as_ref()?, desk.shown_resource()?)
}

fn target<'a>(topology: &'a Topology, shown: &ResourceId) -> Option<(&'a PaneDescriptor, bool)> {
    let source = topology.pane(shown)?;
    if source.session_id == 0 || source.session_name.is_empty() {
        return None;
    }
    let beside = |pane: &&PaneDescriptor| {
        pane.session_id == source.session_id
            && pane.terminal_id != *shown
            && pane.terminal_id.host() == shown.host()
    };
    let bypane =
        |pane: &PaneDescriptor| pane.name.as_deref().or(pane.title.as_deref()) == Some("bypane");
    if bypane(source) {
        let origin = topology.pane(source.parent.as_ref()?)?;
        return (beside(&origin) && !bypane(origin)).then_some((origin, true));
    }
    let mut companions = topology
        .panes
        .iter()
        .filter(beside)
        .filter(|pane| bypane(pane) && pane.parent.as_ref() == Some(shown));
    let companion = companions.next()?;
    companions.next().is_none().then_some((companion, false))
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

    use super::*;

    #[test]
    fn phone_header_companion_pairs_both_ways_and_refuses_ambiguous_or_moved_panes() {
        let session = SessionId::new(1);
        let window = WindowId::new(1);
        let origin = ResourceId::local(1);
        let companion = ResourceId::local(2);
        let spare = ResourceId::local(3);
        let resources = [&origin, &companion, &spare]
            .map(|id| ResourceInfo::new(id.clone(), window, 80, 24).with_session(Some(session)));
        let snapshot = SessionSnapshot::new(session, window, origin.clone())
            .with_sessions(vec![SessionInfo::new(session, "work")])
            .with_resources(resources.into());
        let mut topology = Topology::from_snapshot(&snapshot);
        topology.panes[1].name = Some("bypane".into());
        topology.panes[1].parent = Some(origin.clone());
        let dest = |t: &Topology, id: &ResourceId| {
            target(t, id).map(|(pane, back)| (pane.terminal_id.clone(), back))
        };
        assert_eq!(dest(&topology, &origin), Some((companion.clone(), false)));
        assert_eq!(dest(&topology, &companion), Some((origin.clone(), true)));
        assert_eq!(dest(&topology, &spare), None);
        topology.panes[2].name = Some("bypane".into());
        topology.panes[2].parent = Some(origin.clone());
        assert_eq!(dest(&topology, &origin), None);
        topology.panes[1].session_id = 2;
        assert_eq!(dest(&topology, &origin), Some((spare, false)));
        assert_eq!(dest(&topology, &companion), None);
    }
}

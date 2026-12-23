//! A pane closing: focus, the detach it may end in, and the empty state.

use super::*;

/// The last pane closing detaches the client, carrying its status (`None`
/// for a signal death, so the CLI can say "killed").
#[test]
fn last_pane_closed_detaches_the_client() {
    for status in [Some(0), None] {
        let pane = tid(1);
        let mut h = H::on(ArrangementDoc::single(pane.clone()), &[&pane]);
        let outcome = h.send(closed(&pane, status));
        assert!(outcome.exit);
        assert_eq!(
            outcome.exit_reason,
            Some(AttachEnd::LastPaneClosed {
                exit_status: status
            })
        );
        assert!(h.mirror.workspace.groups.is_empty());
        assert!(!h.mirror.panes.contains_key(&pane));
    }
}

/// Closing one of several panes keeps the attach: the leaf folds out, focus
/// re-anchors, and a repaint + broadcast + survivor reflow is requested. A
/// non-zero or signal death raises a Warn notice; a clean exit, or a close
/// this client requested (whose marker is drained), does not.
#[test]
fn closing_one_of_several_panes_keeps_the_client_attached() {
    let (left, right) = (tid(1), tid(2));
    for (pane, status, expected, notice) in [
        (&left, Some(0), false, None),
        (&left, Some(137), false, Some("pane 1: exited 137")),
        (
            &right,
            None,
            false,
            Some("pane 2: killed (signal or unknown)"),
        ),
        (&left, Some(137), true, None),
    ] {
        let mut h = H::on(ws1(split2(1, 2, 1)), &[&left, &right]);
        if expected {
            h.mirror.expected_closes.insert(pane.clone());
        }
        let outcome = h.send(closed(pane, status));
        assert!(!outcome.exit);
        assert_eq!(h.mirror.workspace.groups.len(), 1);
        assert!(outcome.layout_replaced && outcome.emit_set_metadata && outcome.reflow_panes);
        assert_eq!(
            outcome.notices.first().map(|n| n.text.as_str()),
            notice,
            "{pane:?} {status:?}"
        );
        if notice.is_some() {
            assert_eq!(outcome.notices.len(), 1);
            assert_eq!(outcome.notices[0].severity, NoticeSeverity::Warn);
        }
        assert!(
            h.mirror.expected_closes.is_empty(),
            "the expectation is consumed"
        );
    }
    let mut h = H::on(ws1(split2(1, 2, 1)), &[&left, &right]);
    h.send(closed(&left, Some(0)));
    assert_eq!(
        h.mirror.focused_resource,
        Some(right),
        "focus re-anchors onto the survivor"
    );
}

/// A close moves focus only off the pane that closed, and then back to the
/// pane focused before it, never to the first pane. `kill-pane` closes
/// through the same frame; a floating overlay never took the focus.
#[test]
fn a_pane_close_keeps_focus_or_hands_it_back() {
    let panes = [&tid(1), &tid(2), &tid(3)];
    let three_across = |focus| {
        let mut state = split2(1, 2, focus);
        let tree = state.tree.as_ref().expect("tree");
        state.tree = Some(
            crate::layout::split_at(tree, &tid(2), &tid(3), SplitDir::Horizontal, 0.5)
                .expect("split"),
        );
        ws1(state)
    };

    let mut h = H::on(three_across(3), &panes);
    h.send(closed(&tid(2), Some(0)));
    assert_eq!(h.leaves(), vec![tid(1), tid(3)]);
    assert_eq!(h.mirror.focused_resource, Some(tid(3)));

    let mut h = H::on(three_across(3), &panes);
    h.focus_trail = vec![tid(1), tid(3)];
    h.mirror.expected_closes.insert(tid(3));
    h.send(closed(&tid(3), None));
    assert_eq!(h.mirror.focused_resource, Some(tid(1)));

    let mut h = H::on(three_across(2), &panes);
    h.mirror
        .pending_floating
        .insert(9, "Agent Board".to_owned());
    h.send(spawned(tid(4)));
    assert_eq!(h.mirror.paint_focus(), Some(tid(4)));
    h.send(closed(&tid(4), Some(0)));
    assert_eq!(h.mirror.focused_resource, Some(tid(2)));
    assert_eq!(h.mirror.paint_focus(), Some(tid(2)));
}

/// `DETACHED` exits with the server's stated reason, including none.
#[test]
fn detached_carries_the_servers_reason_into_the_exit() {
    for reason in [
        None,
        Some(DetachReason::Requested),
        Some(DetachReason::ServerShutdown),
        Some(DetachReason::Replaced),
    ] {
        let mut h = H::on(ArrangementDoc::single(tid(1)), &[&tid(1)]);
        let outcome = h.send(FrameKind::Detached {
            reason,
            message: "diagnostic only".to_owned(),
        });
        assert!(outcome.exit);
        assert_eq!(outcome.exit_reason, Some(AttachEnd::Detached { reason }));
    }
}

/// The last pane of a persistent session closing keeps the attach, leaves
/// the empty state, and clears the dead layout.
#[test]
fn a_persistent_session_stays_attached_when_its_last_pane_closes() {
    let pane = tid(1);
    let mut h = H::on(ArrangementDoc::single(pane.clone()), &[&pane]);
    h.mirror.members.insert(pane.clone());
    h.mirror.lifetime = phux_protocol::wire::frame::SessionLifetime::Persistent;

    let outcome = h.send(closed(&pane, Some(0)));
    assert!(!outcome.exit && outcome.exit_reason.is_none());
    assert!(outcome.clear_layout, "the dead layout is tombstoned");
    assert!(outcome.layout_replaced, "the empty state is painted");
    assert!(h.mirror.workspace.groups.is_empty());
    assert_eq!(h.mirror.focused_resource, None);
    assert!(!h.mirror.panes.contains_key(&pane));
    assert!(h.mirror.members.is_empty());
}

/// R15: an ephemeral session whose last arranged pane closes stays attached
/// while another member runs with no view, keeping the empty arrangement;
/// it detaches when that member ends too, since the session ends with it.
#[test]
fn an_emptied_arrangement_stays_attached_while_members_run() {
    let (shown, hidden) = (tid(1), tid(2));
    let mut h = H::on(ArrangementDoc::single(shown.clone()), &[&shown, &hidden]);
    h.mirror.members.extend([shown.clone(), hidden.clone()]);

    let outcome = h.send(closed(&shown, Some(0)));
    assert!(!outcome.exit, "a member still runs");
    assert!(outcome.layout_replaced && outcome.emit_set_metadata);
    assert!(!outcome.clear_layout, "the empty arrangement is kept");
    assert!(h.mirror.workspace.groups.is_empty());
    assert_eq!(h.mirror.unarranged_members(), vec![hidden.clone()]);

    let outcome = h.send(closed(&hidden, Some(3)));
    assert!(outcome.exit);
    assert_eq!(
        outcome.exit_reason,
        Some(AttachEnd::LastPaneClosed {
            exit_status: Some(3)
        })
    );
}

/// R15: deletion of the attached session detaches; another session's
/// deletion, or an event before the key is known, does not. A lifetime
/// change for this session is adopted.
#[test]
fn deleting_the_attached_session_detaches() {
    use phux_protocol::ids::{Revision, SessionKey};
    use phux_protocol::wire::frame::SessionLifetime;
    let ours = SessionKey::new([1; 16]).expect("key");
    let theirs = SessionKey::new([2; 16]).expect("key");
    let event = |event| FrameKind::Event {
        terminal: None,
        event,
        stamp: None,
    };
    let deleted = |session| {
        event(AgentEvent::SessionDeleted {
            session,
            revision: Revision::new(3),
            name: "scratch".to_owned(),
        })
    };
    let mut h = H::on(ArrangementDoc::single(tid(1)), &[&tid(1)]);
    assert!(!h.send(deleted(ours)).exit, "no key known yet");
    h.mirror.session_key = Some(ours);
    assert!(!h.send(deleted(theirs)).exit);
    h.send(event(AgentEvent::SessionLifetimeChanged {
        session: ours,
        lifetime: SessionLifetime::Persistent,
        revision: Revision::new(2),
    }));
    assert_eq!(h.mirror.lifetime, SessionLifetime::Persistent);
    let outcome = h.send(deleted(ours));
    assert!(outcome.exit);
    assert_eq!(
        outcome.exit_reason,
        Some(AttachEnd::Detached {
            reason: Some(DetachReason::SessionKilled)
        })
    );
}

/// An ephemeral session's deletion arrives ahead of its last member's
/// `RESOURCE_CLOSED`; that close ends the attach and names the exit.
#[test]
fn an_ephemeral_session_deletion_defers_to_its_last_close() {
    use phux_protocol::ids::{Revision, SessionKey};
    use phux_protocol::wire::frame::SessionLifetime;
    let ours = SessionKey::new([1; 16]).expect("key");
    let mut h = H::on(ArrangementDoc::single(tid(1)), &[&tid(1)]);
    h.mirror.session_key = Some(ours);
    h.mirror.lifetime = SessionLifetime::Ephemeral;
    let outcome = h.send(FrameKind::Event {
        terminal: None,
        event: AgentEvent::SessionDeleted {
            session: ours,
            revision: Revision::new(2),
            name: "scratch".to_owned(),
        },
        stamp: None,
    });
    assert!(!outcome.exit, "the last close explains the ending");
    let outcome = h.send(closed(&tid(1), Some(7)));
    assert!(outcome.exit);
    assert_eq!(
        outcome.exit_reason,
        Some(AttachEnd::LastPaneClosed {
            exit_status: Some(7)
        })
    );
}

/// The shown pane of a stack ends: the next one takes its place, and the
/// save that follows still arranges the rest.
#[test]
fn the_shown_pane_of_a_stack_ending_brings_up_the_next() {
    let mut doc = ArrangementDoc::single(tid(1));
    doc.slots.push(crate::layout::Slot {
        strip: vec![tid(1), tid(2), tid(3)],
        default: 0,
        shown: 0,
    });
    let mut h = H::on(doc, &[&tid(1), &tid(2), &tid(3)]);
    let outcome = h.send(closed(&tid(1), Some(0)));
    assert!(!outcome.exit);
    assert_eq!(window_leaves(&h.mirror.workspace, 0), [tid(2)]);
    assert_eq!(h.mirror.focused_resource, Some(tid(2)));
    assert_eq!(h.mirror.workspace.group_of(&tid(3)), Some(0));
    // One behind it ends: the shown one stays.
    h.send(closed(&tid(3), Some(0)));
    assert_eq!(window_leaves(&h.mirror.workspace, 0), [tid(2)]);
    assert!(h.mirror.workspace.slots.is_empty());
}

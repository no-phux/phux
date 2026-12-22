//! Closing the last tab, and what "Closing last tab: Close session" and
//! Undo Close turned off do then.

use phux_client_core::layout::{LayoutNode, Slot};

use super::*;

/// Terminals `1..=N`, running, laid out as `arrangement` in a window whose
/// sessions close with their last tab.
fn closing_sessions<const N: usize>(arrangement: &ArrangementDoc) -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = held(&running::<N>(), arrangement, false);
    rt.update(|d, _| d.set_keeps_empty_sessions(false));
    step(&mut rt);
    outbound(&client);
    (client, rt)
}

/// The panes each hold named, and whether it ends the session.
fn holds(sent: &[Command]) -> Vec<(Vec<ResourceId>, bool)> {
    (sent.iter())
        .filter_map(|command| match command {
            Command::HoldClose {
                ids, end_session, ..
            } => Some((ids.clone(), *end_session)),
            _ => None,
        })
        .collect()
}

fn ends_session(sent: &[Command]) -> bool {
    holds(sent).iter().any(|(_, ends)| *ends)
        || (sent.iter()).any(|command| matches!(command, Command::SessionKill { .. }))
}

/// A pane in no tab was never shown to be closing: the session stays for it.
#[test]
fn the_last_tab_closing_spares_a_pane_in_no_tab() {
    let (client, mut rt) = closing_sessions::<2>(&doc(LayoutNode::Leaf(id(1))));
    rt.update(|d, _| d.close_tab(0));
    assert_eq!(holds(&sent_commands(&client)), [(vec![id(1)], false)]);

    // With Undo off there is no taking it back, so all the more.
    let (client, mut rt) = closing_sessions::<2>(&doc(LayoutNode::Leaf(id(1))));
    rt.update(|d, _| {
        d.set_undo_close_secs(0);
        d.close_tab(0);
    });
    let sent = sent_commands(&client);
    assert!(!ends_session(&sent), "{sent:?}");
    assert_eq!(closes(&sent), 1, "{sent:?}");
}

/// One of two panes in one spot is not the tab.
#[test]
fn closing_one_stacked_pane_spares_the_other() {
    let mut arrangement = doc(LayoutNode::Leaf(id(1)));
    arrangement.slots.push(Slot {
        strip: vec![id(1), id(2)],
        default: 0,
        shown: 0,
    });
    let (client, mut rt) = closing_sessions::<2>(&arrangement);
    rt.update(|d, _| d.close_resource(id(1)));
    assert_eq!(holds(&sent_commands(&client)), [(vec![id(1)], false)]);
}

/// With no tabs at all, one loose pane closing is not "every tab".
#[test]
fn closing_one_loose_pane_spares_the_other() {
    let (client, mut rt) = closing_sessions::<2>(&ArrangementDoc::default());
    rt.update(|d, _| d.close_resource(id(1)));
    assert_eq!(holds(&sent_commands(&client)), [(vec![id(1)], false)]);
}

/// Closing everything still closes the session, in one step or two.
#[test]
fn closing_every_pane_ends_the_session() {
    let mut arrangement = doc(LayoutNode::Leaf(id(1)));
    arrangement.add_group("two".to_owned(), id(2));
    let (client, mut rt) = closing_sessions::<2>(&arrangement);
    rt.update(|d, _| d.close_tab(1));
    assert_eq!(holds(&sent_commands(&client)), [(vec![id(2)], false)]);
    step(&mut rt);
    rt.update(|d, _| d.close_resource(id(1)));
    assert!(ends_session(&sent_commands(&client)));
}

/// The question said the programs end when the tab closes.
#[test]
fn undo_off_ends_the_tab_at_once() {
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("other".to_owned(), id(3));
    arrangement.active = 0;
    let (client, mut rt) = held(&running::<3>(), &arrangement, false);
    rt.update(|d, _| d.set_undo_close_secs(0));
    close_second_tab(&client, &mut rt);
    let sent = sent_commands(&client);
    assert_eq!(closes(&sent), 1, "{sent:?}");
    assert!(!rt.state.recently_closed(&id(3)), "nothing to reopen");
}

/// The question promised an undo, so a pane of a session whose layout was
/// not read yet is held like any other.
#[test]
fn a_pane_of_a_session_not_read_yet_can_still_be_undone() {
    let (client, mut rt) = held(&running::<1>(), &doc(LayoutNode::Leaf(id(1))), false);
    outbound(&client);
    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().unwrap();
        let mut other = topology.sessions[0].clone();
        other.id = 2;
        other.key = phux_protocol::ids::SessionKey::new([9; 16]);
        "other".clone_into(&mut other.name);
        topology.sessions.push(other);
        let mut pane = topology.panes[0].clone();
        (pane.terminal_id, pane.session_id) = (id(9), 2);
        topology.panes.push(pane);
        assert_eq!(d.undo_secs(&[id(9)]), Some(60));
        d.close_resource(id(9));
    });
    let sent = sent_commands(&client);
    assert_eq!(holds(&sent), [(vec![id(9)], false)], "{sent:?}");
    assert_eq!(closes(&sent), 0, "{sent:?}");
}

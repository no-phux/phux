//! Tabs inside one split (slot tabs): the window's own keys show the next
//! tab, its hidden tabs keep their views, and nothing is written. A terminal
//! dropped on a pane joins its slot, and that is written.
use super::*;
use crate::desk::Pending;
use phux_client_core::layout::Slot;

/// Pane 1 beside a slot of 2 (its default) and 3.
fn slotted() -> ArrangementDoc {
    let mut doc = doc(split(1, 2));
    doc.slots.push(Slot {
        strip: vec![id(2), id(3)],
        default: 0,
        shown: 0,
    });
    doc
}

fn terminals() -> Vec<ResourceRecord> {
    (1..=3).map(|n| record(n, ResourceKind::Terminal)).collect()
}

/// [`slotted`] with every close asked about, so what it takes is on record.
fn asking(doc: &ArrangementDoc) -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture(&terminals(), doc);
    rt.update(|d, _| d.settings.confirm_close = true);
    (client, rt)
}

/// A tab is every pane in it, those behind the one its stack shows too.
#[test]
fn closing_a_tab_closes_stacked_panes() {
    let (_client, mut rt) = asking(&slotted());
    rt.update(|d, _| d.close_tab(0));
    let mut asked = rt.state.pending.clone();
    if let Some(Pending::CloseTab(panes)) = &mut asked {
        panes.sort();
    }
    let every = vec![id(1), id(2), id(3)];
    assert_eq!(asked, Some(Pending::CloseTab(every)));
}

/// A lock keeps a tab's last pane, and one of two stacked panes is not it.
#[test]
fn a_locked_tab_lets_one_stacked_pane_close() {
    let mut doc = doc(LayoutNode::Leaf(id(2)));
    doc.slots.push(Slot {
        strip: vec![id(2), id(3)],
        default: 0,
        shown: 0,
    });
    doc.groups[0].locked = true;
    let (_client, mut rt) = asking(&doc);
    rt.update(|d, _| d.close_resource(id(2)));
    assert_eq!(rt.state.pending, Some(Pending::Close(id(2))));
}

/// A layout edit names the revision it was made from: one that another
/// client's edit overtook is not sent under the newer one.
#[test]
fn an_edit_of_an_overtaken_layout_is_not_sent() {
    let (client, mut rt) = fixture(&terminals(), &doc(split(1, 2)));
    let read = rt.state.arrangement(&client);
    let mut theirs = doc(split(1, 2));
    theirs.add_group("theirs".to_owned(), id(3));
    install_arrangement_at(&client, &terminals(), &theirs, 2);
    outbound(&client);
    let sent = read.map(|(base, mut ours)| {
        ours.groups[0].name = "ours".to_owned();
        rt.state.submit_arrangement(&client, base, &ours)
    });
    assert!(matches!(sent, Some(Err(_))), "{sent:?}");
    assert!(outbound(&client).is_empty());
}

/// Closing a mirror that shares a spot with a terminal leaves the terminal in
/// the layout, whichever of the two shows.
#[test]
fn closing_a_stacked_mirror_keeps_the_terminal() {
    let records = mirrors([ResourceKind::Terminal, ResourceKind::AccessibilityTree]);
    for shown in [0, 1] {
        let mut arrangement = doc(LayoutNode::Leaf(id(1 + u32::from(shown == 1))));
        arrangement.slots.push(Slot {
            strip: vec![id(1), id(2)],
            default: shown,
            shown,
        });
        let (client, mut rt) = fixture(&records, &arrangement);
        outbound(&client);
        rt.update(|d, _| d.close_resource(id(2)));
        let written = outbound(&client).into_iter().find_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ArrangementReplace { document, .. },
                ..
            } => Some(document),
            _ => None,
        });
        let left: Vec<_> = (written.iter().flat_map(|doc| &doc.groups))
            .flat_map(|group| phux_client_core::layout::wire::wire_leaves(&group.tree))
            .map(|leaf| (leaf.target, leaf.tabs.len()))
            .collect();
        let kept = phux_protocol::wire::frame::EntryTarget::Member(records[0].key);
        assert_eq!(left, [(kept, 0)], "mirror shown: {}", shown == 1);
    }
}

/// The other panes are those of the other stacks; the focused pane keeps
/// what is stacked with it.
#[test]
fn closing_the_other_panes_takes_whole_stacks() {
    for (focus, others) in [(1, vec![id(2), id(3)]), (2, vec![id(1)])] {
        let (_client, mut rt) = asking(&slotted());
        rt.update(|d, _| d.focus_pane(&id(focus)));
        step(&mut rt);
        rt.update(|d, _| d.close_other_panes());
        assert_eq!(rt.state.pending, Some(Pending::ClosePanes(others)));
    }
}

//! A session's documents are addressable like its terminals: a sidebar
//! row, a palette row, a stop when cycling, and the window title.

use super::*;

#[test]
fn a_document_in_no_known_session_is_named_by_its_record_or_left_out() {
    let records = [
        record(1, ResourceKind::Terminal),
        record(2, ResourceKind::AccessibilityTree),
    ];
    let (_client, mut rt) = fixture(&records, &doc(LayoutNode::Leaf(id(1))));
    let unsessioned = |d: &mut Desk| {
        let topology = d.connection.topology.as_mut().unwrap();
        let listed = topology.resources.iter_mut().find(|r| r.id == id(2));
        listed.unwrap().session_id = 0;
    };
    rt.update(|d, _| unsessioned(d));
    let document = |d: &Desk| d.addressable().iter().find(|r| r.id == id(2)).cloned();
    let named = document(&rt.state).expect("its record names the session");
    assert_eq!(named.session, "work");

    rt.update(|d, _| {
        let entry = d.connection.resources.entries.get_mut(&id(2)).unwrap();
        entry.record.session = SessionKey::new([9; 16]).unwrap();
    });
    assert_eq!(document(&rt.state), None, "no session row called \"\"");
    assert!(
        !rt.state
            .palette_hits()
            .iter()
            .any(|h| matches!(&h.item.target, crate::palette::Target::Terminal { id: shown, .. } if *shown == id(2)))
    );
}

#[test]
fn stepping_in_session_walks_tabs_then_panes_and_wraps() {
    let records = [
        record(1, ResourceKind::Terminal),
        record(2, ResourceKind::Terminal),
        record(3, ResourceKind::Terminal),
    ];
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("second".to_owned(), id(3));
    arrangement.active = 0;
    let (_client, mut rt) = fixture(&records, &arrangement);
    assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, id(1));
    for (step_by, want) in [(1, 2), (1, 3), (1, 1), (-1, 3)] {
        rt.update(|d, _| d.cycle_in_session(step_by));
        step(&mut rt);
        assert_eq!(
            rt.state.connection.shown.as_ref().unwrap().resource,
            id(want)
        );
    }
}

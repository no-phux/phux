//! Killing a tab: what it reaches, and when it is refused with nothing sent.

use phux_protocol::ids::ResourceKey;
use phux_protocol::wire::frame::{
    ArrangementDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget,
};

use super::*;

fn entry(n: u8, key: ResourceKey) -> EntryRef {
    EntryRef::new([n; 16], EntryTarget::Member(key))
}

/// Session `work`: one tab, one shell with another stacked behind it, and a
/// third shell in no tab.
fn one_stack(locked: bool) -> (OrgFixture, [Option<ResourceId>; 2]) {
    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let (shown, hidden) = (fixture.shell(work), fixture.shell(work));
    fixture.shell(work);
    let mut leaf = entry(1, shown);
    leaf.tabs.push(entry(2, hidden));
    let mut group = ArrangementGroup::new([7; 16], None, ArrangementNode::Leaf(leaf));
    group.locked = locked;
    let groups = vec![group];
    fixture.arrangement(work, ArrangementDoc { groups });
    let panes = [fixture.live(&shown), fixture.live(&hidden)];
    (fixture, panes)
}

/// The question before a kill can say what does not show.
#[tokio::test]
async fn a_plan_counts_the_panes_that_do_not_show() {
    for (target, unseen) in [("work:0", Some((2, 1))), ("work:0.0", None), ("work", None)] {
        let (fixture, _) = one_stack(false);
        let (_dir, mut conn, _server) = crate::testkit::connect_one(org_spec(fixture)).await;
        let Ok(selector) = crate::selector::parse(target) else {
            panic!("{target}");
        };
        let plan = resolve(&mut conn, &selector, target, None, &mut Vec::new()).await;
        assert_eq!(
            plan.map(|plan| plan.unseen()).ok(),
            Some(unseen),
            "{target}"
        );
    }
}

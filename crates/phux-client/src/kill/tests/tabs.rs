//! Killing a tab: what it reaches, and when it is refused with nothing sent.

use phux_protocol::ids::ResourceKey;
use phux_protocol::wire::frame::{
    ArrangementDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget,
};

use super::*;
use crate::selector::AgentResolveError;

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

/// The pane each close named; `None` for a batch.
fn closed(seen: &[FrameKind]) -> Vec<Option<ResourceId>> {
    (seen.iter())
        .filter_map(|frame| match frame {
            FrameKind::Command { command, .. } => Some(command),
            _ => None,
        })
        .filter_map(|command| match command {
            Command::KillResource { terminal_id, .. } => Some(Some(terminal_id.clone())),
            Command::KillResources { .. } => Some(None),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_tab_is_every_pane_in_it() {
    let (fixture, panes) = one_stack(false);
    let (killed, _, seen) = run_selected_through(org_spec(fixture), "work:0").await;
    assert!(killed.is_ok(), "{killed:?}");
    assert_eq!(closed(&seen), panes);
}

/// `work:0.0` is what one position shows; the pane behind it stays.
#[tokio::test]
async fn one_position_of_a_tab_is_the_pane_it_shows() {
    let (fixture, [shown, _]) = one_stack(false);
    let (killed, _, seen) = run_selected_through(org_spec(fixture), "work:0.0").await;
    assert!(killed.is_ok(), "{killed:?}");
    assert_eq!(closed(&seen), [shown]);
}

/// A lock is all or nothing: no pane ends before the refusal.
#[tokio::test]
async fn a_locked_tab_is_refused_before_any_pane_ends() {
    let (fixture, _) = one_stack(true);
    let (killed, _, seen) = run_selected_through(org_spec(fixture), "work:0").await;
    let message = killed.map_err(|err| err.to_string());
    assert!(
        matches!(&message, Err(message) if message.contains("locked")),
        "{message:?}"
    );
    assert_eq!(closed(&seen), []);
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

/// A tab whose layout cannot be read is refused: without it `work:0` would
/// mean every pane of the session, and each would be killed.
#[tokio::test]
async fn failed_layout_read_refuses_the_target() {
    let refusal = Refusal::InvalidArgument {
        field: "arrangement".to_owned(),
        reason: "unreadable".to_owned(),
    };
    let (fixture, _) = one_stack(false);
    let spec = org_spec(fixture.refuse_next("arrangement_get", refusal));
    let (killed, _, seen) = run_selected_through(spec, "work:0").await;
    assert!(
        matches!(
            killed,
            Err(KillError::Agent(AgentResolveError::LayoutUnread { .. }))
        ),
        "{killed:?}"
    );
    assert_eq!(closed(&seen), []);
}

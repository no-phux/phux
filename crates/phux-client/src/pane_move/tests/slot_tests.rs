use phux_protocol::wire::frame::SessionLifetime;

use super::*;
use crate::layout::wire::{EntryBinding, HandleMap, from_protocol, to_protocol};
use crate::layout::{Group, LayoutNode, LayoutState};

#[tokio::test]
async fn same_session_move_keeps_the_selected_tab_shown_locally() {
    let mut fixture = crate::testkit::OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let keys = [(); 3].map(|()| fixture.shell(work));
    let panes = keys.map(|key| fixture.live(&key).unwrap());
    let handles = HandleMap::from_pairs(keys.into_iter().zip(panes.iter().cloned().map(Some)));
    let mut initial = ArrangementDoc::from_groups(vec![Group::new(
        "main".to_owned(),
        LayoutState {
            tree: Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(LayoutNode::Leaf(panes[0].clone())),
                right: Box::new(LayoutNode::Leaf(panes[1].clone())),
            }),
            focus: Some(panes[1].clone()),
        },
    )]);
    initial.add_tab(&panes[2], &panes[0]).unwrap();
    fixture.arrangement(
        work,
        to_protocol(&initial, &handles, &EntryBinding::default()).unwrap(),
    );
    let dir = tempfile::tempdir().unwrap();
    let (socket, server) = serve_one(dir.path(), ScriptSpec::new().organization(fixture));
    let mut conn = Connection::connect(&socket).await.unwrap();

    let outcome = move_pane(
        &mut conn,
        panes[2].clone(),
        panes[1].clone(),
        SplitDir::Vertical,
        0.6,
    )
    .await
    .unwrap();
    assert!(!outcome.cross_session);
    assert_eq!(
        outcome.destination_workspace.groups[0].state.focus,
        Some(panes[2].clone()),
        "focus follows the moved Terminal identity"
    );
    drop(conn);
    let written = server
        .await
        .unwrap()
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ArrangementReplace { document, .. },
                ..
            } => Some(from_protocol(document, &handles).0),
            _ => None,
        })
        .expect("move write");
    assert_eq!(written.slots, initial.slots, "showing the tab stays local");
}

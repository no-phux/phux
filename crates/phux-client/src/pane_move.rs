//! The existing-pane move shared by headless and interactive clients.
//!
//! Same-session: one arrangement edit ([`crate::layout_ops`]). Cross-session
//! against a server that advertises `ORGANIZATION`: one `RESOURCE_MOVE`
//! (membership only; the server prunes the source arrangement in the same
//! transaction), then a compare-and-swap edit of the destination
//! arrangement, undone by `ORGANIZATION_UNDO` of the move's receipt when the
//! placement cannot be written. The [`ResourceId`] is never replaced and the process keeps running.

#[cfg(test)]
mod tests {
    mod slot_tests;

    use phux_protocol::wire::frame::FrameKind;

    use super::*;
    use crate::layout::leaves;
    use crate::testkit::{ScriptSpec, serve_one};

    /// A cross-session move is a membership move plus a
    /// compare-and-swap of the destination arrangement: no `MOVE_RESOURCE`,
    /// no source cleanup write (the server prunes the source arrangement).
    #[tokio::test]
    async fn a_cross_session_move_rides_resource_move_and_the_destination_arrangement() {
        use phux_protocol::wire::frame::{
            ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget,
            SessionLifetime,
        };
        let mut fixture = crate::testkit::OrgFixture::new();
        let work = fixture.session("work", SessionLifetime::Persistent);
        let play = fixture.session("play", SessionLifetime::Persistent);
        let a = fixture.shell(work);
        let b = fixture.shell(play);
        fixture.arrangement(
            play,
            WireDoc {
                groups: vec![ArrangementGroup::new(
                    [3; 16],
                    None,
                    ArrangementNode::Leaf(EntryRef::new([4; 16], EntryTarget::Member(b))),
                )],
            },
        );
        let (pane_a, pane_b) = (fixture.live(&a).unwrap(), fixture.live(&b).unwrap());
        let dir = tempfile::tempdir().unwrap();
        let spec = ScriptSpec::new().organization(fixture);
        let (socket, server) = serve_one(dir.path(), spec);
        let mut conn = Connection::connect(&socket).await.unwrap();
        let outcome = move_pane(
            &mut conn,
            pane_a.clone(),
            pane_b.clone(),
            SplitDir::Horizontal,
            0.5,
        )
        .await
        .unwrap();
        assert!(outcome.cross_session);
        assert_eq!(outcome.destination_session_name, "play");
        assert_eq!(
            leaves(
                outcome.destination_workspace.groups[0]
                    .state
                    .tree
                    .as_ref()
                    .unwrap()
            ),
            vec![pane_b, pane_a]
        );
        drop(conn);
        let seen = server.await.unwrap();
        let count = |pick: fn(&FrameKind) -> bool| seen.iter().filter(|f| pick(f)).count();
        assert_eq!(
            count(|f| matches!(
                f,
                FrameKind::Command {
                    command: Command::ResourceMove { .. },
                    ..
                }
            )),
            1
        );
        assert_eq!(
            count(|f| matches!(
                f,
                FrameKind::Command {
                    command: Command::ArrangementReplace { .. },
                    ..
                }
            )),
            1
        );
        assert_eq!(count(|f| matches!(f, FrameKind::MoveResource { .. })), 0);
        assert_eq!(count(|f| matches!(f, FrameKind::SetMetadata { .. })), 0);
    }
}

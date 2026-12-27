//! The existing-pane move shared by headless and interactive clients.
//!
//! Same-session: one arrangement edit ([`crate::layout_ops`]). Cross-session
//! against a server that advertises `ORGANIZATION`: one `RESOURCE_MOVE`
//! (membership only; the server prunes the source arrangement in the same
//! transaction), then a compare-and-swap edit of the destination
//! arrangement, undone by `ORGANIZATION_UNDO` of the move's receipt when the
//! placement cannot be written. The [`ResourceId`] is never replaced and the process keeps running.

use phux_protocol::ids::{ResourceId, SessionId};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, StateScope};
use phux_protocol::wire::info::SessionSnapshot;
use thiserror::Error;

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::layout::{ArrangementDoc, SplitDir};
use crate::layout_ops::{LayoutMutation, LayoutOps, LayoutOpsError};

/// A confirmed pane move and the destination topology that won publication.
#[derive(Debug, Clone)]
pub(crate) struct PaneMoveOutcome {
    /// Fresh server-reported name of the destination session.
    pub destination_session_name: String,
    /// Confirmed destination workspace, suitable for immediate TUI adoption.
    pub destination_workspace: ArrangementDoc,
    /// Whether L1 ownership crossed a session boundary.
    pub cross_session: bool,
}

/// Failures from the canonical move transaction.
#[derive(Debug, Error)]
pub(crate) enum PaneMoveError {
    /// Source and destination must be distinct.
    #[error("source and destination must be different panes")]
    SamePane,
    /// ADR-0056 currently supports only panes local to the serving server.
    #[error("source and destination must be local panes; satellite panes are not supported")]
    SatellitePane,
    /// The fresh server snapshot no longer contains one selected pane.
    #[error("the {role} pane is no longer present in the server snapshot")]
    UnknownPane {
        /// Which selected pane disappeared.
        role: &'static str,
    },
    /// The server refused the ownership move.
    #[error("server refused the pane move: {0}")]
    MoveRefused(String),
    /// An organization request failed before membership changed.
    #[error(transparent)]
    Org(#[from] crate::org::OrgError),
    /// Destination geometry did not publish and ownership rollback was attempted.
    #[error("destination layout write failed ({error}); {rollback}")]
    DestinationLayout {
        /// Layout publication failure.
        error: String,
        /// Whether ownership could be restored.
        rollback: &'static str,
    },
    /// The same-session arrangement edit failed.
    #[error(transparent)]
    Layout(#[from] LayoutOpsError),
    /// Control connection or snapshot protocol failed before ownership changed.
    #[error(transparent)]
    Transport(#[from] AttachError),
}

/// Move `source` beside `target` on a dedicated control connection,
/// preserving the source Terminal identity.
///
/// # Errors
///
/// Refuses stale, same-pane, satellite, and invalid-layout selections before
/// changing ownership. A cross-session placement failure reports whether the
/// move was undone.
pub(crate) async fn move_pane(
    conn: &mut Connection,
    source: ResourceId,
    target: ResourceId,
    dir: SplitDir,
    ratio: f32,
) -> Result<PaneMoveOutcome, PaneMoveError> {
    if source == target {
        return Err(PaneMoveError::SamePane);
    }
    if !matches!(source, ResourceId::Local { .. }) || !matches!(target, ResourceId::Local { .. }) {
        return Err(PaneMoveError::SatellitePane);
    }

    let snapshot = read_snapshot(conn, 1).await?;
    let source_session = crate::resource::session_of(&snapshot, &source)
        .ok_or(PaneMoveError::UnknownPane { role: "source" })?;
    let destination_session =
        crate::resource::session_of(&snapshot, &target).ok_or(PaneMoveError::UnknownPane {
            role: "destination",
        })?;
    let destination_session_name = session_name(&snapshot, destination_session)
        .ok_or(PaneMoveError::UnknownPane {
            role: "destination",
        })?
        .to_owned();

    if source_session == destination_session {
        let mut workspace = LayoutOps::new(conn, source_session, 2)
            .mutate(LayoutMutation::Move {
                source: source.clone(),
                target,
                dir,
                ratio,
            })
            .await?;
        // The client that initiated the move keeps showing its selected tab.
        // Apply that choice after publishing the shared layout.
        workspace.show_tab(&source);
        return Ok(PaneMoveOutcome {
            destination_session_name,
            destination_workspace: workspace,
            cross_session: false,
        });
    }

    move_by_record(
        conn,
        &source,
        &target,
        destination_session,
        destination_session_name,
        dir,
        ratio,
    )
    .await
}

/// A cross-session move: `RESOURCE_MOVE`, then the destination arrangement
/// edit, undone when the edit cannot be written.
async fn move_by_record(
    conn: &mut Connection,
    source: &ResourceId,
    target: &ResourceId,
    destination_session: SessionId,
    destination_session_name: String,
    dir: SplitDir,
    ratio: f32,
) -> Result<PaneMoveOutcome, PaneMoveError> {
    let inventory =
        crate::org::fetch(conn, phux_protocol::wire::frame::OrgFilter::All, 0x6e00).await?;
    let source_key = inventory
        .resource_by_live(source)
        .ok_or(PaneMoveError::UnknownPane { role: "source" })?
        .key;
    let destination_key = inventory
        .session_by_live(destination_session)
        .ok_or(PaneMoveError::UnknownPane {
            role: "destination",
        })?
        .key;
    let receipt = match crate::org::move_resource(conn, source_key, destination_key).await {
        Ok(receipt) => receipt,
        Err(crate::org::OrgError::Refused(refusal)) => {
            return Err(PaneMoveError::MoveRefused(crate::org::refusal_sentence(
                &refusal,
            )));
        }
        Err(error) => return Err(error.into()),
    };
    let placed = LayoutOps::new(conn, destination_session, 0x6e40)
        .mutate_or_seed(
            ArrangementDoc::single(target.clone()),
            LayoutMutation::Split {
                target: target.clone(),
                new_pane: source.clone(),
                dir,
                ratio,
            },
        )
        .await;
    match placed {
        Ok(destination_workspace) => Ok(PaneMoveOutcome {
            destination_session_name,
            destination_workspace,
            cross_session: true,
        }),
        Err(error) => {
            let rollback = if crate::org::undo(conn, &receipt).await.is_ok() {
                "the move was undone"
            } else {
                "the move could not be undone; inspect and place the pane explicitly"
            };
            Err(PaneMoveError::DestinationLayout {
                error: error.to_string(),
                rollback,
            })
        }
    }
}

async fn read_snapshot(
    conn: &mut Connection,
    request_id: u32,
) -> Result<SessionSnapshot, AttachError> {
    let result = conn
        .request(
            request_id,
            Command::GetState {
                scope: StateScope::Server,
            },
        )
        .await?
        .into_result_ignoring_interleaved();
    match result {
        CommandResult::OkWith(CommandValue::State(snapshot)) => Ok(snapshot),
        other => Err(AttachError::Protocol(format!(
            "GET_STATE returned {other:?}"
        ))),
    }
}

fn session_name(snapshot: &SessionSnapshot, session: SessionId) -> Option<&str> {
    snapshot
        .sessions
        .iter()
        .find(|candidate| candidate.id == session)
        .map(|candidate| candidate.name.as_str())
}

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

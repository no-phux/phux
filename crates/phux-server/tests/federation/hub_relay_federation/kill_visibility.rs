//! Kill visibility through a hub (phux-t8nn): the hub answers a satellite kill only
//! after the satellite answered, and the satellite's reply follows its
//! commit, so the hub's very next aggregated `GET_STATE` omits the killed
//! Terminals. Each victim traps `SIGHUP`, so its process outlives the reply
//! by the satellite's full pane-kill grace.

use super::*;
use phux_protocol::ids::IdempotencyKey;
use phux_protocol::wire::frame::{SESSION_KEEP_EMPTY_KEY, encode_session_keep_empty};
use phux_server_testkit::{command, hangup_proof_script};

fn lists(snapshot: &SessionSnapshot, pane: &ResourceId) -> bool {
    snapshot
        .resources
        .iter()
        .any(|resource| &resource.id == pane)
}

#[test]
fn a_relayed_kill_reply_is_the_satellites_committed_teardown() {
    phux_server_testkit::run_local(async {
        let fed = Fed::boot().await;
        let mut hub = fed.linked_hub().await;

        let mut panes = Vec::new();
        for request_id in [8100, 8101] {
            let spawn = on_satellite(
                "sat",
                Spawn::command(&["/bin/sh", "-c", &hangup_proof_script()]),
            );
            let SpawnResult::Ok(pane) = spawn_resource(&mut hub, request_id, spawn).await else {
                panic!("satellite spawn failed");
            };
            panes.push(pane);
        }
        let (before, _) = state_via_hub(&mut hub, 8102).await;
        assert!(panes.iter().all(|pane| lists(&before, pane)), "{before:?}");

        let kill_one = phux_server_testkit::kill(panes[0].clone());
        assert_eq!(command(&mut hub, 8103, kill_one).await, CommandResult::Ok);
        let (after_one, _) = state_via_hub(&mut hub, 8104).await;
        assert!(
            !lists(&after_one, &panes[0]),
            "KILL_RESOURCE: {after_one:?}"
        );

        let kill_rest = phux_server_testkit::kill_all(vec![panes[1].clone()]);
        assert_eq!(command(&mut hub, 8105, kill_rest).await, CommandResult::Ok);
        let (after_all, _) = state_via_hub(&mut hub, 8106).await;
        assert!(
            !lists(&after_all, &panes[1]),
            "KILL_RESOURCES: {after_all:?}"
        );
        drop(hub);
        fed.shutdown().await;
    });
}

/// A `KILL_RESOURCES` through a hub that names every pane of a satellite's
/// persistent session closes them there and leaves that session standing.
#[test]
fn a_relayed_batch_keeps_the_satellites_persistent_session() {
    phux_server_testkit::run_local(async {
        for key in [None, IdempotencyKey::new([7; 16])] {
            let fed = Fed::boot().await;
            let mut satellite = fed.satellite().await;
            let (before, _) = state_via_hub(&mut satellite, 1).await;
            let [only] = before.sessions.as_slice() else {
                panic!("one satellite session, got {:?}", before.sessions);
            };
            let keep = phux_server_testkit::set_metadata(
                2,
                Scope::Global,
                SESSION_KEEP_EMPTY_KEY,
                encode_session_keep_empty(&only.name, true),
            );
            phux_server_testkit::send_frame(&mut satellite, &keep).await;
            let (marked, _) = state_via_hub(&mut satellite, 3).await;
            assert!(marked.sessions[0].keep_empty);

            let mut hub = fed.linked_hub().await;
            let every = before.resources.iter().map(|pane| {
                let id = pane.id.local_id().expect("a satellite's own pane");
                ResourceId::satellite("sat", id)
            });
            let kill = Command::KillResources {
                ids: every.collect(),
                operation_id: key,
            };
            let result = command(&mut hub, 8200, kill).await;
            assert!(!matches!(result, CommandResult::Error { .. }), "{result:?}");

            let (after, _) = state_via_hub(&mut satellite, 4).await;
            assert!(after.resources.is_empty(), "{:?}", after.resources);
            assert_eq!(after.sessions.len(), 1, "keyed: {}", key.is_some());
            assert_eq!(after.sessions[0].name, only.name);
            drop((satellite, hub));
            fed.shutdown().await;
        }
    });
}

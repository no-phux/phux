//! A held `HOLD_CLOSE` that ends a session names its panes, which can move
//! while it waits: the approval is for the session its record shows.

use super::*;

fn end_of(pane: &WireResourceId, grace_ms: u32) -> Command {
    Command::HoldClose {
        ids: vec![pane.clone()],
        grace_ms,
        end_session: true,
    }
}

fn ends_world() -> World {
    let world = world(|_, _| {
        let requester = "inventory,observe,signal,?terminate@global".to_owned();
        let approver = "inventory,signal,terminate@global".to_owned();
        vec![(REQUESTER, vec![requester]), (APPROVER, vec![approver])]
    });
    world.state.with_mut(|s| {
        for name in ["alpha", "beta"] {
            s.set_session_keep_empty(name, true, &phux_core::Actor::owner());
        }
    });
    world
}

/// The sessions still there.
fn left(state: &SharedState) -> [bool; 2] {
    state.with(|s| ["alpha", "beta"].map(|name| s.registry().session_by_name(name).is_some()))
}

/// Trade the panes of `alpha` and `beta`.
fn swap_panes(world: &World) {
    world.state.with_mut(|s| {
        let owner = phux_core::Actor::owner();
        for (pane, to) in [(&world.alpha, "beta"), (&world.beta, "alpha")] {
            let pane = s.idspace.resource_from_wire(pane);
            let to = s.registry().session_by_name(to);
            let moved = pane
                .zip(to)
                .map(|(p, to)| s.move_resource_to(p, to, &owner));
            assert_eq!(moved, Some(Ok(())));
        }
    });
}

#[tokio::test(flavor = "current_thread")]
async fn an_approved_end_never_reaches_another_session() {
    crate::runtime::test_support::local(async {
        for grace_ms in [0, 50] {
            let world = ends_world();
            let requester = connect(&world.state, REQUESTER, TransportType::Quic).await;
            let approver = connect(&world.state, APPROVER, TransportType::Quic).await;
            requester.send(&command(HELD, end_of(&world.alpha, grace_ms)));
            let id = the_pending_approval(&world.state).await;
            swap_panes(&world);
            approver.send(&decision(1, id, APPROVAL_APPROVE));
            let result = requester.result(HELD).await;
            assert!(
                matches!(&result, CommandResult::Error { code: ErrorCode::PreconditionFailed, message }
                    if message.contains("session")),
                "{result:?}"
            );
            tokio::time::sleep(Duration::from_millis(120)).await;
            assert_eq!(left(&world.state), [true, true], "grace {grace_ms}");
            requester.finish().await;
            approver.finish().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn an_approved_end_shows_and_ends_its_session() {
    crate::runtime::test_support::local(async {
        let world = ends_world();
        let requester = connect(&world.state, REQUESTER, TransportType::Quic).await;
        let approver = connect(&world.state, APPROVER, TransportType::Quic).await;
        requester.send(&command(HELD, end_of(&world.alpha, 0)));
        let id = the_pending_approval(&world.state).await;
        let key = world.state.with(|s| {
            let key = s.sessions().by_name("alpha").map(|record| record.key);
            key.and_then(crate::org_wire::session_key)
        });
        let subjects = key.map(|key| {
            let pane = crate::audit::terminal_selector(&world.alpha);
            serde_json::json!([format!("session:{key}"), pane])
        });
        assert!(subjects.is_some());
        let entry = record(&world.state, id).unwrap_or_default();
        assert_eq!(entry["method"], "HOLD_CLOSE");
        assert_eq!(Some(&entry["subjects"]), subjects.as_ref());
        approver.send(&decision(1, id, APPROVAL_APPROVE));
        assert_eq!(requester.result(HELD).await, CommandResult::Ok);
        assert_eq!(left(&world.state), [false, true]);
        requester.finish().await;
        approver.finish().await;
    })
    .await;
}

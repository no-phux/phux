//! A paired grant whose `OBSERVE` and `INVENTORY` sets differ, against a real
//! server: `ATTACHED` and `GET_STATE` are different views of one live graph,
//! and neither closes what the other lists.

use super::*;

#[test]
fn an_inventory_narrower_than_observe_never_closes_an_attached_pane() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let owner = Runtime::connect(Target::uds(&server.socket), options()).unwrap();
        wait_for_status(&owner, Status::Attached).await;
        // A scope names a pane by its lasting key: its number is this server's own.
        let (listed, key) = {
            let topology = owner.topology().unwrap();
            let pane = &topology.panes[0];
            (pane.terminal_id.clone(), pane.key.unwrap())
        };
        let hidden = spawn_cat(&owner).await;

        let inventory = format!("inventory@resource:{key}");
        let target = device::quic(&server, &["bind,observe@global", &inventory]);
        let scoped = Runtime::connect(target, options()).unwrap();
        wait_for_status(&scoped, Status::Attached).await;
        let attached = scoped.topology().unwrap();
        assert!(attached.pane(&listed).is_some() && attached.pane(&hidden).is_some());
        let _ = scoped.take_events();

        scoped
            .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
            .unwrap();
        wait_until("the INVENTORY view", || {
            scoped
                .topology()
                .is_some_and(|topology| topology.pane(&hidden).is_none())
        })
        .await;
        assert!(
            !scoped.take_events().iter().any(|event| matches!(
                event,
                Event::TerminalClosed { terminal_id, .. } if *terminal_id == hidden
            )),
            "a pane the grant observes but cannot inventory is alive"
        );
        assert!(!scoped.is_closed(&hidden));
        assert!(scoped.input_ready(&hidden));

        scoped.close();
        owner.close();
        server.stop().await.unwrap();
    })
    .unwrap();
}

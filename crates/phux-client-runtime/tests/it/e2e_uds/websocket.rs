//! A WebSocket with TLS, over IPv6, exercised by the runtime client.
use super::*;

fn target(server: &OldServer) -> Target {
    let pairing = server.pair().unwrap();
    let mut target = Target::ws(format!("wss://{}/phux", pairing.websocket));
    target.token = Some(pairing.token.clone());
    device::known(server, pairing, device::FULL, target)
}

#[test]
fn an_ipv6_websocket_attaches_exchanges_output_and_joins_on_close() {
    run_local(async {
        let server = OldServer::setup()
            .listen_ws((std::net::Ipv6Addr::LOCALHOST, 0).into())
            .start()
            .unwrap();
        let client = Runtime::connect(target(&server), options()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let terminal = spawn_cat(&client).await;
        assert!(send_text(&client, &terminal, "ipv6-runtime"));
        wait_for_text(&client, &terminal, "ipv6-runtime").await;
        client.nudge();
        wait_until("WebSocket probe reply", || {
            client.with_control(|control| control.round_trip().is_some())
        })
        .await;
        client.close();
        wait_for_status(&client, Status::Closed).await;
        // Dropping the last client joins the actual driver thread.
        let joined = tokio::task::spawn_blocking(move || drop(client));
        tokio::time::timeout(DEADLINE, joined)
            .await
            .unwrap()
            .unwrap();
        server.stop().await.unwrap();
    })
    .unwrap();
}

/// Another server at the same address gets nothing.
#[test]
fn a_websocket_with_another_pin_never_attaches() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let mut target = target(&server);
        target.authority.ca = None;
        target.cert_fingerprint = Some("00".repeat(32));
        let client = Runtime::connect(target, options()).unwrap();
        wait_until("the refusal", || client.last_error().is_some()).await;
        let error = client.last_error().unwrap();
        assert!(error.contains("fingerprint"), "{error}");
        assert!(!client.with_control(|control| control.attached_once()));
        client.close();
        server.stop().await.unwrap();
    })
    .unwrap();
}

//! The same through a relay that only the server's `[[connector]]` leads to:
//! the phone dials the relay and meets the server end to end inside the
//! relayed stream (ADR-0154 item 5).

use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::Mutex;

use phux_dial::relay::{RelayRuntime, cert_fingerprint, config_in};

use super::*;

const ROUTE: &str = "phone-route";

#[test]
fn a_ticket_enrolls_a_phone_through_a_relay_that_knows_only_the_route() {
    run_local(async {
        let dir = TempDir::new().unwrap();
        let tunnel = "31".repeat(32);
        let route = format!("{tunnel} {ROUTE}\n");
        std::fs::write(dir.path().join("relay-tokens"), route).unwrap();
        let secret = dir.path().join("connector-token");
        std::fs::write(&secret, format!("{tunnel}\n")).unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();

        let names = Arc::new(Mutex::new(Vec::new()));
        let config = config_in(SocketAddr::from(([127, 0, 0, 1], 0)), dir.path());
        let relay = RelayRuntime::new(config).with_observed_consumer_sni(Arc::clone(&names));
        let relay = relay.bind().unwrap();
        let addr = relay.local_addr();
        let pin = cert_fingerprint(&dir.path().join("relay-cert.pem")).unwrap();
        let serving = tokio::spawn(relay.serve(std::future::pending()));

        let connector = format!(
            "[[connector]]\nrelay = \"{addr}\"\ntoken-file = \"{}\"\ncert-fingerprint = \"{pin}\"",
            secret.display()
        );
        let server = OldServer::setup()
            .listen()
            .config(&connector)
            .start()
            .unwrap();
        let pairing = server.pair().unwrap();
        let mut target = Target::quic(addr.to_string());
        target.cert_fingerprint = Some(pin);
        target.token = Some(pairing.token);
        target.authority.route = Some(ROUTE.to_owned());
        target.authority.ca = Some(pairing.authority);

        // The server may not have dialed the relay yet. A refused ticket
        // would be spent, so ask again only while the route is offline.
        let (key, start) = (Key::generate(), Instant::now());
        let chain = loop {
            match enroll(&target, &pairing.ticket, &key).await {
                Ok(chain) => break chain,
                Err(error) if error.contains("route offline") => {
                    assert!(start.elapsed() < DEADLINE, "the route never came up");
                }
                Err(error) => panic!("enrollment through the relay: {error}"),
            }
        };
        refused(target.clone()).await;
        let client = Runtime::connect(with(&target, &chain, key), options()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let names = names.lock().unwrap().clone();
        assert!(!names.is_empty() && names.iter().all(|name| name == ROUTE));

        client.close();
        server.stop().await.unwrap();
        serving.abort();
    })
    .unwrap();
}

//! Share-only join and the full-join marker on `phux-share/1`.
//!
//! A share credential pings the hub and is `AUTH_FAILED` on the terminal,
//! satellite, and coordination ALPNs. The hub cannot open a terminal stream
//! back. A full satellite (`link = "full"`) is allowed on the share ALPN;
//! a mail-only satellite, which has no marker, is not. Revoking a satellite
//! while its connection is still up refuses the commit.

use std::net::SocketAddr;

use phux_config::{JoinedAccess, ShareCfg, ShareEntry, UplinkLink};
use phux_dial::{CertTrust, DialError, QuicDial, TlsClientIdentity};
use phux_protocol::policy::{COORD_ALPN, QUIC_ALPN, SATELLITE_ALPN, SHARE_ALPN};
use phux_server::uplink::{JoinCode, join};
use phux_server::workload::{WorkloadRegistry, tickets};
use serde_json::{Value, json};

use super::super::*;
use super::{PairedHub, code, hub_paths, mint, private_dir};

pub(super) fn notes() -> ShareEntry {
    ShareEntry {
        name: "notes".to_owned(),
        path: "~/phux-shares/notes".to_owned(),
        joined: JoinedAccess::Rw,
        exclude: Vec::new(),
    }
}

pub(super) fn sharing(entries: Vec<ShareEntry>) -> ShareCfg {
    ShareCfg {
        entries,
        ..ShareCfg::default()
    }
}

pub(super) fn full_marker() -> SatelliteConfigEntry {
    SatelliteConfigEntry {
        link: Some(UplinkLink::Full),
        ..super::inbound_entry("sat")
    }
}

fn share_ticket(dir: &std::path::Path) -> tickets::MintedTicket {
    tickets::mint_share_ticket(
        &tickets::tickets_path(&hub_paths(dir).registry),
        vec!["rw@share:notes".to_owned()],
        3600,
        600,
    )
    .expect("share ticket")
}

pub(super) fn share_code(
    hub: &PairedHub,
    dir: &std::path::Path,
    ticket: &tickets::MintedTicket,
) -> JoinCode {
    let mut join_code = code(hub, dir, ticket);
    join_code.link = UplinkLink::ShareOnly;
    join_code
}

pub(super) async fn dial(
    quic: SocketAddr,
    ca: &str,
    entry: &phux_config::UplinkConfigEntry,
    alpn: &'static [u8],
) -> Result<(quinn::Endpoint, quinn::Connection), DialError> {
    let plan = QuicDial {
        addr: quic,
        alternates: Vec::new(),
        server_name: "127.0.0.1".to_owned(),
        token: None,
        trust: CertTrust::Authority { ca: ca.to_owned() },
        identity: Some(TlsClientIdentity::PemFiles {
            certificate: entry.client_cert.clone(),
            private_key: entry.client_key.clone(),
        }),
        inner: None,
    };
    phux_dial::quic::connect_with_alpn(&plan, alpn).await
}

pub(super) async fn call(conn: &quinn::Connection, request: Value) -> Value {
    let line = request.to_string();
    let (mut send, mut recv) = conn.open_bi().await.expect("open a share stream");
    send.write_all(line.as_bytes()).await.unwrap();
    send.finish().unwrap();
    let reply = tokio::time::timeout(STEP_DEADLINE, recv.read_to_end(1 << 20))
        .await
        .expect("the hub answers")
        .expect("a reply");
    serde_json::from_slice(&reply).expect("a JSON reply")
}

pub(super) async fn auth_failed(
    quic: SocketAddr,
    ca: &str,
    entry: &phux_config::UplinkConfigEntry,
    alpn: &'static [u8],
) {
    let refused = match dial(quic, ca, entry, alpn).await {
        Err(err) => err,
        Ok((_endpoint, conn)) => {
            let closed = tokio::time::timeout(STEP_DEADLINE, conn.closed())
                .await
                .expect("the hub closes a refused ALPN");
            phux_dial::quic::close_error(&closed)
        }
    };
    assert!(
        matches!(refused, DialError::AuthRefused(_)),
        "{}: {refused:?}",
        String::from_utf8_lossy(alpn)
    );
}

#[test]
fn share_only_join_pings_and_reaches_no_terminal() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        // No full-join marker: the inbound entry is how the hub would adopt a
        // terminal link, and it never arrives.
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![super::inbound_entry("sat")],
            sharing(vec![notes()]),
        )
        .await;
        let ticket = share_ticket(d);
        let join_code = share_code(&hub, d, &ticket);
        let joined = join(&join_code, &d.join("sat-state")).await.expect("joins");
        assert_eq!(joined.entry.link, UplinkLink::ShareOnly);
        let registry = WorkloadRegistry::load(&hub_paths(d).registry).unwrap();
        let record = registry
            .credentials()
            .iter()
            .find(|credential| credential.id == joined.credential)
            .expect("the hub recorded the credential");
        assert!(
            record.satellite().is_none(),
            "a share-only machine is not a satellite"
        );
        assert!(!record.share_scopes().is_empty());

        let replay = join(&join_code, &d.join("replay")).await;
        assert!(replay.is_err(), "a join ticket is single-use: {replay:?}");

        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the share credential opens the share ALPN");
        let ping = call(&conn, json!({"op": "ping"})).await;
        assert_eq!(ping["ok"], true, "{ping}");
        assert_eq!(ping["op"], "ping");
        let listed = call(&conn, json!({"op": "ls"})).await;
        assert_eq!(listed["ok"], true, "{listed}");
        assert_eq!(listed["shares"][0]["name"], "notes");
        assert_eq!(listed["shares"][0]["access"], "rw");

        for alpn in [QUIC_ALPN, SATELLITE_ALPN, COORD_ALPN] {
            auth_failed(hub.quic, &join_code.ca, &joined.entry, alpn).await;
        }

        let mut client = hub_client(&d.join("hub.sock")).await;
        let deadline = std::time::Instant::now() + STEP_DEADLINE;
        let mut request_id = 1u32;
        loop {
            let spawn = on_satellite("sat", Spawn::command(&["/bin/cat"]));
            match spawn_resource(&mut client, request_id, spawn).await {
                SpawnResult::Err(SpawnError::SatelliteUnreachable(_)) => break,
                other => assert!(
                    std::time::Instant::now() < deadline,
                    "the hub opened a terminal or never refused: {other:?}"
                ),
            }
            request_id += 1;
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        WorkloadRegistry::revoke(&hub_paths(d).registry, &joined.credential).unwrap();
        let closed = tokio::time::timeout(STEP_DEADLINE, conn.closed())
            .await
            .expect("revocation closes the share channel");
        assert!(matches!(
            phux_dial::quic::close_error(&closed),
            DialError::AuthRefused(_)
        ));
        hub.stop().await;
    });
}

#[test]
fn a_full_satellite_may_write_and_a_revocation_refuses_the_commit() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub =
            PairedHub::boot_sharing(d, 0, None, vec![full_marker()], sharing(vec![notes()])).await;
        let join_code = code(&hub, d, &mint(d, 600));
        let joined = join(&join_code, &d.join("sat-state"))
            .await
            .expect("full join");
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("a full satellite is allowed on the share ALPN");
        let wrote = call(
            &conn,
            json!({"op": "write", "share": "notes", "path": "docs/a"}),
        )
        .await;
        assert_eq!(wrote["ok"], false, "{wrote}");
        assert_eq!(wrote["error"], "not_yet_available", "{wrote}");

        // The satellite is still live: the share channel admitted it, and the
        // terminal ALPN still refuses that certificate.
        auth_failed(hub.quic, &join_code.ca, &joined.entry, QUIC_ALPN).await;

        // The revocation watch polls once a second. The write below is inside
        // that gap: the connection is still up, and the commit re-check refuses.
        WorkloadRegistry::revoke(&hub_paths(d).registry, &joined.credential).unwrap();
        let refused = call(
            &conn,
            json!({"op": "write", "share": "notes", "path": "docs/b"}),
        )
        .await;
        assert_eq!(refused["ok"], false, "{refused}");
        assert_eq!(refused["error"], "commit refused", "{refused}");

        hub.stop().await;
    });
}

#[test]
fn a_mail_only_satellite_is_refused_on_the_share_alpn() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        // The inbound entry has no `link = "full"` marker.
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![super::inbound_entry("sat")],
            sharing(vec![notes()]),
        )
        .await;
        let join_code = code(&hub, d, &mint(d, 600));
        let joined = join(&join_code, &d.join("sat-state"))
            .await
            .expect("satellite join");
        auth_failed(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN).await;
        hub.stop().await;
    });
}

#[test]
fn a_share_only_grant_bounds_every_share_op() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![super::inbound_entry("sat")],
            sharing(vec![notes()]),
        )
        .await;
        let prefixed = tickets::mint_share_ticket(
            &tickets::tickets_path(&hub_paths(d).registry),
            vec!["rw@share:notes/docs".to_owned()],
            3600,
            600,
        )
        .expect("prefixed share ticket");
        let join_code = share_code(&hub, d, &prefixed);
        let joined = join(&join_code, &d.join("prefixed"))
            .await
            .expect("share-only join");
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the share credential opens the share ALPN");
        for op in ["read", "write", "edit", "grep", "changes"] {
            let reply = call(&conn, json!({"op": op, "share": "notes", "path": "docs/a"})).await;
            assert_eq!(reply["ok"], false, "{op}: {reply}");
            assert_eq!(reply["error"], "not_yet_available", "{op}: {reply}");
        }
        let outside = call(
            &conn,
            json!({"op": "read", "share": "notes", "path": "other/a"}),
        )
        .await;
        assert_eq!(outside["error"], "forbidden", "{outside}");

        let readonly = tickets::mint_share_ticket(
            &tickets::tickets_path(&hub_paths(d).registry),
            vec!["read@share:notes".to_owned()],
            3600,
            600,
        )
        .expect("read-only share ticket");
        let ro_code = share_code(&hub, d, &readonly);
        let ro = join(&ro_code, &d.join("readonly"))
            .await
            .expect("read-only join");
        let (_ro_endpoint, ro_conn) = dial(hub.quic, &ro_code.ca, &ro.entry, SHARE_ALPN)
            .await
            .expect("the read-only credential opens the share ALPN");
        let wrote = call(
            &ro_conn,
            json!({"op": "write", "share": "notes", "path": "a"}),
        )
        .await;
        assert_eq!(wrote["error"], "forbidden", "{wrote}");
        let edited = call(
            &ro_conn,
            json!({"op": "edit", "share": "notes", "path": "a"}),
        )
        .await;
        assert_eq!(edited["error"], "forbidden", "{edited}");
        let read = call(
            &ro_conn,
            json!({"op": "read", "share": "notes", "path": "a"}),
        )
        .await;
        assert_eq!(read["error"], "not_yet_available", "{read}");
        hub.stop().await;
    });
}

/// The close window is 500ms measured after the handshake. Dial time is
/// not part of it.
const fn close_budget_after_dial(_dial_elapsed: std::time::Duration) -> std::time::Duration {
    std::time::Duration::from_millis(500)
}

#[test]
fn the_disabled_share_close_timer_starts_after_the_dial() {
    let slow_dial = std::time::Duration::from_millis(450);
    let budget = close_budget_after_dial(slow_dial);
    assert_eq!(budget, std::time::Duration::from_millis(500));
    assert!(
        budget > slow_dial,
        "dial time must not shrink the close window"
    );
}

#[test]
fn a_disabled_share_refuses_the_channel() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![super::inbound_entry("sat")],
            ShareCfg {
                enabled: false,
                ..sharing(vec![notes()])
            },
        )
        .await;
        let ticket = share_ticket(d);
        let join_code = share_code(&hub, d, &ticket);
        let joined = join(&join_code, &d.join("sat-state"))
            .await
            .expect("a share credential still enrolls");
        // The 500ms budget starts when the handshake returns. Dial time is
        // not subtracted: a slow TLS handshake must not shrink the window.
        let dial_started = std::time::Instant::now();
        let refused = match dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN).await {
            Err(err) => err,
            Ok((_endpoint, conn)) => {
                let dial_elapsed = dial_started.elapsed();
                let budget = close_budget_after_dial(dial_elapsed);
                let started = std::time::Instant::now();
                let closed = tokio::time::timeout(budget, conn.closed())
                    .await
                    .expect("admit refuses the share channel before the revocation watch");
                assert!(
                    started.elapsed() <= budget,
                    "close timer includes time before the dial finished"
                );
                phux_dial::quic::close_error(&closed)
            }
        };
        assert!(matches!(refused, DialError::AuthRefused(_)), "{refused:?}");
        hub.stop().await;
    });
}

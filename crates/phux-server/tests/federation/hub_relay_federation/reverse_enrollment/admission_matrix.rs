//! The S03 admission cells that gate a release.
//!
//! Each test fails if the behavior it names is removed: a revoked grant's
//! next write is `commit refused` only because the share lock re-reads the
//! registry; a live full join's channel closes when that credential is
//! revoked or its `link = "full"` marker disappears; an expired grant and a
//! terminal credential are `AUTH_FAILED` on `phux-share/1`; a live satellite
//! is `AUTH_FAILED` on `phux-quic/1` before anyone revokes it.

use std::sync::{Arc, Mutex};

use phux_config::{JoinedAccess, ShareEntry, UplinkLink};
use phux_dial::DialError;
use phux_protocol::policy::{QUIC_ALPN, SHARE_ALPN};
use phux_server::uplink::join;
use phux_server::workload::{CredentialKind, WorkloadRegistry, tickets};
use serde_json::json;

use super::satellite_share::{auth_failed, call, dial, full_marker, notes, share_code, sharing};
use super::{PairedHub, code, hub_paths, mint, private_dir};

#[test]
fn a_revoked_share_grant_is_refused_under_the_lock() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(d, 0, None, Vec::new(), sharing(vec![notes()])).await;
        let ticket = tickets::mint_share_ticket(
            &tickets::tickets_path(&hub_paths(d).registry),
            vec!["rw@share:notes".to_owned()],
            3600,
            600,
        )
        .expect("share ticket");
        let join_code = share_code(&hub, d, &ticket);
        let joined = join(&join_code, &d.join("sat-state"))
            .await
            .expect("share-only join");
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the share credential opens the share channel");
        let wrote = call(
            &conn,
            json!({"op": "write", "share": "notes", "path": "docs/a"}),
        )
        .await;
        assert_eq!(wrote["error"], "not_yet_available", "{wrote}");

        // Inside the one-second revocation poll the connection is still up.
        // The write re-reads the registry under the share lock.
        WorkloadRegistry::revoke(&hub_paths(d).registry, &joined.credential).unwrap();
        let refused = call(
            &conn,
            json!({"op": "write", "share": "notes", "path": "docs/b"}),
        )
        .await;
        assert_eq!(refused["error"], "commit refused", "{refused}");
        hub.stop().await;
    });
}

#[test]
fn a_live_full_join_closes_when_revoked_or_unmarked() {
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
            .expect("the full satellite opens the share channel");
        let ping = call(&conn, json!({"op": "ping"})).await;
        assert_eq!(ping["ok"], true, "{ping}");
        WorkloadRegistry::revoke(&hub_paths(d).registry, &joined.credential).unwrap();
        let closed = tokio::time::timeout(super::super::STEP_DEADLINE, conn.closed())
            .await
            .expect("revocation closes the live share channel");
        assert!(matches!(
            phux_dial::quic::close_error(&closed),
            DialError::AuthRefused(_)
        ));
        hub.stop().await;
    });
}

#[test]
fn removing_the_full_marker_closes_the_live_share_channel() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let satellites = Arc::new(Mutex::new(vec![full_marker()]));
        let shares = Arc::new(Mutex::new(sharing(vec![notes()])));
        let read_satellites = Arc::clone(&satellites);
        let read_shares = Arc::clone(&shares);
        let hub = PairedHub::boot_sharing_live(d, 0, vec![full_marker()], move || {
            Ok((
                read_shares.lock().expect("shares").clone(),
                read_satellites.lock().expect("satellites").clone(),
            ))
        })
        .await;
        let join_code = code(&hub, d, &mint(d, 600));
        let joined = join(&join_code, &d.join("sat-state"))
            .await
            .expect("full join");
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the full satellite opens the share channel");
        assert_eq!(call(&conn, json!({"op": "ping"})).await["ok"], true);
        satellites.lock().expect("satellites")[0].link = None;
        let closed = tokio::time::timeout(super::super::STEP_DEADLINE, conn.closed())
            .await
            .expect("losing link = full closes the live share channel");
        assert!(matches!(
            phux_dial::quic::close_error(&closed),
            DialError::AuthRefused(_)
        ));
        hub.stop().await;
    });
}

#[test]
fn an_expired_share_grant_is_auth_failed() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(d, 0, None, Vec::new(), sharing(vec![notes()])).await;
        // `credential_seconds = 1` is not a clock this cell can use. Unix time
        // is whole seconds, and `validate_share_expiry` requires a remaining
        // TTL of at least one second when the credential is recorded. Redeem
        // stamps `now + 1`; if registration falls on the next second the TTL
        // is 0, enrollment refuses, and "the grant is live at redemption"
        // panics before any later wait (the main failure, 0.120s in). The
        // sibling cells' hour cannot expire during enrollment. The expired
        // state is the registry record, written to the past before the dial.
        let ticket = tickets::mint_share_ticket(
            &tickets::tickets_path(&hub_paths(d).registry),
            vec!["rw@share:notes".to_owned()],
            3600,
            600,
        )
        .expect("share ticket");
        let join_code = share_code(&hub, d, &ticket);
        let joined = join(&join_code, &d.join("sat-state"))
            .await
            .expect("the grant is live at redemption");
        expire_enrolled_share_grant(&hub_paths(d).registry, &joined.credential);
        auth_failed(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN).await;
        hub.stop().await;
    });
}

/// Set the enrolled share credential's `expires_at` to Unix time 1.
///
/// A spent grant still loads (`share_scopes` keeps an expiry in the past on
/// the record). Admission must then refuse it. The replacement is a new
/// owner-only inode, the same way an editor saves the registry.
fn expire_enrolled_share_grant(registry: &std::path::Path, credential: &str) {
    use std::os::unix::fs::PermissionsExt;
    let raw = std::fs::read_to_string(registry).expect("the registry is readable");
    let mut value: serde_json::Value = serde_json::from_str(&raw).expect("the registry is JSON");
    let credentials = value["credentials"]
        .as_array_mut()
        .expect("the registry lists credentials");
    let record = credentials
        .iter_mut()
        .find(|record| record["id"].as_str() == Some(credential))
        .expect("the enrolled share credential is in the registry");
    record["expires_at"] = json!(1);
    let bytes = serde_json::to_vec_pretty(&value).expect("the registry encodes");
    let tmp = registry.with_extension("expired");
    std::fs::write(&tmp, bytes).expect("the replacement registry is written");
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
        .expect("the replacement registry is owner-only");
    std::fs::rename(&tmp, registry).expect("the registry is replaced");
}

#[test]
fn a_live_satellite_is_refused_on_quic() {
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
            .expect("still a live full join");
        assert_eq!(call(&conn, json!({"op": "ping"})).await["ok"], true);
        auth_failed(hub.quic, &join_code.ca, &joined.entry, QUIC_ALPN).await;
        hub.stop().await;
    });
}

#[test]
fn a_terminal_credential_is_auth_failed_on_the_share_alpn() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(d, 0, None, Vec::new(), sharing(vec![notes()])).await;
        let ticket = tickets::mint_ticket(
            &tickets::tickets_path(&hub_paths(d).registry),
            vec!["observe@global".to_owned()],
            tickets::DEFAULT_CREDENTIAL_SECONDS,
            600,
        )
        .expect("terminal ticket");
        let join_code = code(&hub, d, &ticket);
        let joined = join(&join_code, &d.join("term-state"))
            .await
            .expect("terminal enrollment");
        let registry = WorkloadRegistry::load(&hub_paths(d).registry).unwrap();
        let record = registry
            .credentials()
            .iter()
            .find(|credential| credential.id == joined.credential)
            .expect("the hub recorded the credential");
        assert!(
            matches!(record.kind(), CredentialKind::Terminal { .. }),
            "a device ticket is a terminal credential"
        );
        auth_failed(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN).await;
        hub.stop().await;
    });
}

fn folder(joined: JoinedAccess, exclude: &[&str]) -> ShareEntry {
    ShareEntry {
        name: "notes".to_owned(),
        path: "~/phux-shares/notes".to_owned(),
        joined,
        exclude: exclude.iter().map(|name| (*name).to_owned()).collect(),
    }
}

async fn full_join(
    hub: &PairedHub,
    dir: &std::path::Path,
) -> (phux_server::uplink::JoinCode, phux_server::uplink::Joined) {
    let join_code = code(hub, dir, &mint(dir, 600));
    let joined = join(&join_code, &dir.join("sat-state"))
        .await
        .expect("full join");
    (join_code, joined)
}

#[test]
fn a_read_only_full_join_cannot_write() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![full_marker()],
            sharing(vec![folder(JoinedAccess::Ro, &[])]),
        )
        .await;
        let (join_code, joined) = full_join(&hub, d).await;
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("ro still opens the share channel");
        let listed = call(&conn, json!({"op": "ls"})).await;
        assert_eq!(listed["shares"][0]["access"], "ro", "{listed}");
        let wrote = call(&conn, json!({"op": "write", "share": "notes", "path": "a"})).await;
        assert_eq!(wrote["error"], "forbidden", "{wrote}");
        hub.stop().await;
    });
}

#[test]
fn a_none_folder_is_hidden_from_ls() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![full_marker()],
            sharing(vec![folder(JoinedAccess::None, &[])]),
        )
        .await;
        let (join_code, joined) = full_join(&hub, d).await;
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the full join is still admitted");
        let listed = call(&conn, json!({"op": "ls"})).await;
        let names = listed["shares"].as_array().cloned().unwrap_or_default();
        assert!(
            names.iter().all(|share| share["name"] != "notes"),
            "joined none is hidden from ls: {listed}"
        );
        hub.stop().await;
    });
}

#[test]
fn an_excluded_machine_gets_no_implicit_share() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let hub = PairedHub::boot_sharing(
            d,
            0,
            None,
            vec![full_marker()],
            sharing(vec![folder(JoinedAccess::Rw, &["sat"])]),
        )
        .await;
        let (join_code, joined) = full_join(&hub, d).await;
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the full join is still admitted");
        let listed = call(&conn, json!({"op": "ls"})).await;
        let names = listed["shares"].as_array().cloned().unwrap_or_default();
        assert!(
            names.iter().all(|share| share["name"] != "notes"),
            "exclude hides the folder: {listed}"
        );
        let wrote = call(&conn, json!({"op": "write", "share": "notes", "path": "a"})).await;
        assert_eq!(wrote["error"], "not found", "{wrote}");
        hub.stop().await;
    });
}

#[test]
fn explicit_mail_only_and_share_only_entries_get_no_implicit_share() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        for link in [UplinkLink::MailOnly, UplinkLink::ShareOnly] {
            let mut entry = full_marker();
            entry.link = Some(link);
            let hub =
                PairedHub::boot_sharing(d, 0, None, vec![entry], sharing(vec![notes()])).await;
            let join_code = code(&hub, d, &mint(d, 600));
            let state = d.join(link.as_str());
            let joined = join(&join_code, &state).await.expect("satellite join");
            auth_failed(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN).await;
            hub.stop().await;
        }
    });
}

#[test]
fn a_config_file_reload_hides_the_share() {
    phux_server_testkit::run_local(async {
        let dir = private_dir();
        let d = dir.path();
        let path = d.join("share-view.json");
        let snap = serde_json::json!({
            "shares": [notes()],
            "satellites": [full_marker()],
        });
        std::fs::write(&path, serde_json::to_vec(&snap).unwrap()).unwrap();
        let read_path = path.clone();
        let hub = PairedHub::boot_sharing_live(d, 0, vec![full_marker()], move || {
            let bytes = std::fs::read(&read_path).map_err(|err| err.to_string())?;
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
            let entries: Vec<ShareEntry> =
                serde_json::from_value(value["shares"].clone()).map_err(|err| err.to_string())?;
            let satellites = serde_json::from_value(value["satellites"].clone())
                .map_err(|err| err.to_string())?;
            Ok((sharing(entries), satellites))
        })
        .await;
        let (join_code, joined) = full_join(&hub, d).await;
        let (_endpoint, conn) = dial(hub.quic, &join_code.ca, &joined.entry, SHARE_ALPN)
            .await
            .expect("the file on disk admits the full join");
        let listed = call(&conn, json!({"op": "ls"})).await;
        assert_eq!(listed["shares"][0]["name"], "notes", "{listed}");
        let hidden = serde_json::json!({
            "shares": [folder(JoinedAccess::None, &[])],
            "satellites": [full_marker()],
        });
        std::fs::write(&path, serde_json::to_vec(&hidden).unwrap()).unwrap();
        let again = call(&conn, json!({"op": "ls"})).await;
        let names = again["shares"].as_array().cloned().unwrap_or_default();
        assert!(
            names.iter().all(|share| share["name"] != "notes"),
            "reloading the file must hide the folder: {again}"
        );
        hub.stop().await;
    });
}

//! A share credential is its own kind. It is not a terminal credential and
//! not a satellite credential, and every terminal admission path refuses it.

use std::sync::Arc;

use jiff::Timestamp;
use phux_protocol::policy::{PeerIdentity, TransportType};
use phux_protocol::scope::{ScopeGrammarError, ScopeGrant, TerminalScopeSet};
use phux_protocol::share::ShareScope;

use super::*;
use crate::auth::AuthenticatedCredential;
use crate::policy::{PolicyEngine, ScopedPolicy};

fn enroll_share(
    paths: &WorkloadPaths,
    grant: &str,
) -> (CertificateDer<'static>, RegisteredCredential) {
    let prepared = prepare_enrollment(paths, &request(), in_an_hour()).unwrap();
    let leaf = leaf_of(prepared.issued_chain_pem().unwrap());
    let registered = prepared
        .commit_share(&paths.registry, &[grant.to_owned()], in_an_hour())
        .unwrap();
    (leaf, registered)
}

fn enroll_satellite(paths: &WorkloadPaths) -> CertificateDer<'static> {
    let prepared = prepare_enrollment(paths, &request(), in_an_hour()).unwrap();
    let leaf = leaf_of(prepared.issued_chain_pem().unwrap());
    WorkloadRegistry::register_satellite(
        &paths.registry,
        prepared.public_key(),
        "sat",
        in_an_hour(),
    )
    .unwrap();
    leaf
}

#[test]
fn share_and_satellite_and_terminal_credentials_do_not_cross_lookup() {
    let fx = fixture();
    let (terminal_leaf, terminal) = enroll(&fx.paths, &["observe@host"]);
    let satellite_leaf = enroll_satellite(&fx.paths);
    let (share_leaf, share) = enroll_share(&fx.paths, "read@share:notes/docs");

    let registry = WorkloadRegistry::load(&fx.paths.registry).unwrap();
    assert!(
        registry.lookup_certificate(share_leaf.as_ref()).is_none(),
        "a share key is not a terminal credential"
    );
    assert!(registry.lookup(&share.id).is_none());
    assert!(
        registry
            .lookup_satellite_certificate(share_leaf.as_ref())
            .is_none()
    );
    assert!(registry.lookup_satellite(&share.id).is_none());

    let (id, scopes) = registry
        .lookup_share_certificate(share_leaf.as_ref())
        .expect("the share credential");
    assert_eq!(id.as_str(), share.id);
    assert_eq!(scopes.len(), 1);
    assert_eq!(scopes[0].to_string(), "read@share:notes/docs");
    assert!(scopes[0].is_current_at(Timestamp::now().as_second()));

    assert!(
        registry
            .lookup_share_certificate(terminal_leaf.as_ref())
            .is_none()
    );
    assert!(
        registry
            .lookup_share_certificate(satellite_leaf.as_ref())
            .is_none()
    );
    assert!(
        registry
            .lookup_certificate(satellite_leaf.as_ref())
            .is_none()
    );
    assert!(
        registry
            .lookup_satellite_certificate(terminal_leaf.as_ref())
            .is_none()
    );
    assert_eq!(
        registry
            .lookup_certificate(terminal_leaf.as_ref())
            .unwrap()
            .id,
        terminal.id
    );

    let reloading = ReloadingWorkloadRegistry::load(fx.paths.registry.clone()).unwrap();
    assert!(reloading.lookup_certificate(share_leaf.as_ref()).is_none());
    assert!(
        reloading
            .lookup_share_certificate(share_leaf.as_ref())
            .is_some()
    );
    assert!(
        reloading
            .lookup_satellite_certificate(share_leaf.as_ref())
            .is_none()
    );
}

#[test]
fn a_share_credential_is_refused_by_every_terminal_scope_admission_path() {
    let fx = fixture();
    let (leaf, registered) = enroll_share(&fx.paths, "rw@share:notes");
    let registry = WorkloadRegistry::load(&fx.paths.registry).unwrap();
    let record = registry
        .credentials()
        .iter()
        .find(|credential| credential.id == registered.id)
        .unwrap();

    // `lookup` / `lookup_certificate` are what QUIC (`workload_credential`),
    // WebSocket (`admit_upgrade`), inner TLS, HELLO (`scoped_grant`), and
    // delegation (`principal_holds_credential`) all read. A share credential
    // matches `CredentialKind::Terminal` in none of them.
    assert!(registry.lookup(&registered.id).is_none());
    assert!(registry.lookup_certificate(leaf.as_ref()).is_none());
    assert!(matches!(record.kind(), CredentialKind::Share { .. }));
    assert!(
        record.ceiling().is_err(),
        "a share grant has no terminal ceiling"
    );
    assert!(record.scopes().is_empty());
    assert!(record.satellite().is_none());
    assert_eq!(
        ScopeGrant::parse("rw@share:notes"),
        Err(ScopeGrammarError::UnknownVerb)
    );
    assert!(TerminalScopeSet::parse_all(&["rw@share:notes".to_owned()]).is_err());

    let added =
        WorkloadRegistry::change_scope(&fx.paths.registry, &registered.id, "input@host", true);
    assert!(added.is_err(), "a share credential takes no terminal scope");
    let (terminal_leaf, terminal) = enroll(&fx.paths, &["observe@host"]);
    let share_on_terminal =
        WorkloadRegistry::change_scope(&fx.paths.registry, &terminal.id, "read@share:notes", true);
    assert!(
        share_on_terminal
            .unwrap_err()
            .to_string()
            .contains("never carries a share grant"),
        "a terminal credential never carries a share grant"
    );
    let smuggled = prepare_enrollment(&fx.paths, &request(), in_an_hour()).unwrap();
    let refused = smuggled.commit(
        &fx.paths.registry,
        vec!["read@share:other".to_owned()],
        in_an_hour(),
    );
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("never carries a share grant")
    );
    assert!(
        WorkloadRegistry::load(&fx.paths.registry)
            .unwrap()
            .lookup_certificate(terminal_leaf.as_ref())
            .is_some()
    );

    let forged = AuthenticatedCredential {
        id: registered.id.clone(),
        principal: registered.id.clone(),
        scopes: vec!["rw@share:notes".to_owned()],
        issued_at: Timestamp::now(),
        expires_at: None,
        generation: registered.generation,
        registry_instance: None,
        subject: None,
        managed: None,
    };
    let policy = ScopedPolicy::paired(Arc::new(
        ReloadingWorkloadRegistry::load(fx.paths.registry.clone()).unwrap(),
    ));
    let peer = PeerIdentity {
        uid: 1,
        pid: None,
        exe_path: None,
        mcp_host_key: None,
        transport: TransportType::Quic,
        source_addr: Some(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
    };
    let hello = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(policy.authorize_hello(&peer, Some(&forged)));
    assert!(
        hello.is_err(),
        "HELLO refuses a share credential: {hello:?}"
    );
}

#[test]
fn a_loaded_share_grant_cannot_outlive_twelve_hours_plus_slack() {
    let now = Timestamp::now().as_second();
    let grants = vec!["read@share:notes".to_owned()];
    let within = now + MAX_SHARE_TTL_SECONDS + SHARE_EXPIRY_SLACK_SECONDS;
    assert!(super::super::validate::share_scopes(&grants, Some(within)).is_ok());
    let beyond = within + 1;
    assert!(super::super::validate::share_scopes(&grants, Some(beyond)).is_err());
    assert!(super::super::validate::share_scopes(&grants, Some(1)).is_ok());
}

#[test]
fn share_ttl_expiry_is_honoured() {
    let open = ShareScope::parse("read@share:notes").unwrap();
    assert!(open.is_current_at(i64::MAX));
    assert!(!open.with_expiry(Some(10)).is_current_at(10));

    let fx = fixture();
    let (leaf, _) = enroll_share(&fx.paths, "read@share:notes/docs");
    let registry = WorkloadRegistry::load(&fx.paths.registry).unwrap();
    assert!(registry.lookup_share_certificate(leaf.as_ref()).is_some());

    let raw = std::fs::read_to_string(&fx.paths.registry).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value["credentials"][0]["expires_at"] = serde_json::json!(1);
    let bytes = serde_json::to_vec_pretty(&value).unwrap();
    replace_with(&fx.paths.registry, &bytes, 0o600);
    let expired = WorkloadRegistry::load(&fx.paths.registry).unwrap();
    assert!(
        expired.lookup_share_certificate(leaf.as_ref()).is_none(),
        "an expired share grant is not returned"
    );
    assert!(expired.lookup_certificate(leaf.as_ref()).is_none());
}

#[test]
fn minting_and_revoking_a_share_grant_writes_an_audit_row() {
    let fx = fixture();
    let dir = tempfile::tempdir().unwrap();
    crate::audit::capture_for_test(dir.path(), crate::audit::ROTATE_BYTES);
    let reloading = ReloadingWorkloadRegistry::load(fx.paths.registry.clone()).unwrap();
    let (leaf, registered) = enroll_share(&fx.paths, "read@share:album/img");
    assert!(reloading.lookup_share_certificate(leaf.as_ref()).is_some());
    WorkloadRegistry::revoke(&fx.paths.registry, &registered.id).unwrap();
    assert!(reloading.lookup_share_certificate(leaf.as_ref()).is_none());
    crate::audit::release_test_capture();

    let records: Vec<crate::audit::AuditRecord> = crate::audit::read_records(dir.path())
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let added = records
        .iter()
        .find(|record| record.kind == crate::audit::Kind::CredentialAdded && record.action == "add")
        .expect("mint writes an audit row");
    assert_eq!(added.target.as_deref(), Some(registered.id.as_str()));
    assert_eq!(added.detail["share"][0], "read@share:album/img");
    let removed = records
        .iter()
        .find(|record| {
            record.kind == crate::audit::Kind::CredentialRemoved && record.action == "remove"
        })
        .expect("revoke writes an audit row");
    assert_eq!(removed.target.as_deref(), Some(registered.id.as_str()));
    assert_eq!(removed.detail["share"][0], "read@share:album/img");
}

#[test]
fn a_share_ticket_enrolls_a_share_credential_and_not_a_satellite() {
    let fx = fixture();
    let minted = tickets::mint_share_ticket(
        &tickets::tickets_path(&fx.paths.registry),
        vec!["rw@share:notes/docs".to_owned()],
        3600,
        600,
    )
    .unwrap();
    assert!(
        tickets::mint_share_ticket(
            &tickets::tickets_path(&fx.paths.registry),
            vec!["read@share:notes".to_owned()],
            super::MAX_SHARE_TTL_SECONDS + 1,
            600,
        )
        .is_err()
    );
    let key = KeyPair::generate().unwrap();
    let csr = CertificateParams::new(vec!["client".to_owned()])
        .unwrap()
        .serialize_request(&key)
        .unwrap();
    let enrolled = tickets::enroll_with_ticket(
        &fx.paths,
        &hex::decode(&minted.secret_hex).unwrap(),
        csr.der(),
    )
    .unwrap();
    let registry = WorkloadRegistry::load(&fx.paths.registry).unwrap();
    let record = registry
        .credentials()
        .iter()
        .find(|credential| credential.id == enrolled.credential)
        .unwrap();
    assert!(matches!(record.kind(), CredentialKind::Share { .. }));
    assert!(registry.lookup(&enrolled.credential).is_none());
    assert!(registry.lookup_satellite(&enrolled.credential).is_none());
    assert_eq!(record.share_scopes()[0].to_string(), "rw@share:notes/docs");
}

#[test]
fn a_named_share_only_machine_lasts_until_revoked_and_is_not_a_satellite() {
    let fx = fixture();
    let minted = tickets::mint_durable_share_ticket(
        &tickets::tickets_path(&fx.paths.registry),
        vec!["rw@share:notes".to_owned()],
        600,
    )
    .unwrap();
    let stored = std::fs::read_to_string(tickets::tickets_path(&fx.paths.registry)).unwrap();
    assert!(
        stored.contains("\"durable\":true") || stored.contains("\"durable\": true"),
        "{stored}"
    );
    assert!(
        !stored.contains("\"credential_seconds\":0")
            && !stored.contains("\"credential_seconds\": 0"),
        "{stored}"
    );
    let key = KeyPair::generate().unwrap();
    let csr = CertificateParams::new(vec!["client".to_owned()])
        .unwrap()
        .serialize_request(&key)
        .unwrap();
    let enrolled = tickets::enroll_with_ticket(
        &fx.paths,
        &hex::decode(&minted.secret_hex).unwrap(),
        csr.der(),
    )
    .unwrap();
    assert!(
        tickets::enroll_with_ticket(
            &fx.paths,
            &hex::decode(&minted.secret_hex).unwrap(),
            csr.der(),
        )
        .is_err(),
        "a share ticket is single-use"
    );
    let registry = WorkloadRegistry::load(&fx.paths.registry).unwrap();
    let record = registry
        .credentials()
        .iter()
        .find(|credential| credential.id == enrolled.credential)
        .unwrap();
    assert!(record.expires_at.is_none());
    assert!(matches!(record.kind(), CredentialKind::Share { .. }));
    assert!(registry.lookup(&enrolled.credential).is_none());
    assert!(registry.lookup_satellite(&enrolled.credential).is_none());
    assert!(registry.lookup_certificate(&[]).is_none());
}

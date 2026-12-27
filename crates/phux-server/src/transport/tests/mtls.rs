use super::*;

/// One mTLS WebSocket attempt: the admitted identity, or `None` when the
/// listener refused it (and the client's dial then failed).
async fn mtls_attempt(
    listener: &WsListener,
    url: &str,
    token: &str,
    identity: &phux_dial::TlsClientIdentity,
) -> Option<crate::auth::ConnectionIdentity> {
    let dial = phux_dial::WsDial {
        url: url.to_owned(),
        token: Some(token.to_owned()),
        trust: phux_dial::CertTrust::SkipVerify,
        tls_server_name: None,
        identity: None,
    };
    let (accepted, dialed) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            listener.accept(),
            phux_dial::ws::dial_with_identity(&dial, identity)
        )
    })
    .await
    .expect("the attempt settles");
    let admitted = accepted.ok().map(|(_, _, admitted)| admitted);
    assert_eq!(dialed.is_ok(), admitted.is_some());
    admitted
}

/// With a workload CA, WSS maps the client certificate through the
/// registry exactly as QUIC does: the token stays outer admission, an
/// enrolled certificate becomes the credential, and a missing
/// certificate, wrong token, or revoked credential is refused live.
#[tokio::test]
async fn wss_with_a_configured_ca_looks_up_the_client_certificate_like_quic() {
    use crate::workload::{ReloadingWorkloadRegistry, WorkloadPaths, WorkloadRegistry};
    let dir = tempfile::tempdir().unwrap();
    let leaf = dir.path().join("leaf.pem");
    let leaf_key = dir.path().join("leaf-key.pem");
    crate::transport::tls::ensure_self_signed_for(&leaf, &leaf_key, &["localhost".to_owned()])
        .unwrap();
    let paths = WorkloadPaths::in_dir(dir.path());
    crate::workload::init_authority(&paths.ca_cert, &paths.ca_key).unwrap();

    let client_key = rcgen::KeyPair::generate().unwrap();
    let client_cert = dir.path().join("client.pem");
    let client_key_path = dir.path().join("client.key");
    let enrolled = paths.enroll_test_key(&client_key, &client_cert);
    std::fs::write(&client_key_path, client_key.serialize_pem()).unwrap();

    let tokens = dir.path().join("tokens.json");
    crate::auth::write_test_credential(&tokens, &TEST_TOKEN);
    let acceptor = crate::transport::tls::acceptor_from_pem_with_client_ca(
        &leaf,
        &leaf_key,
        Some(
            &crate::workload::authority_certificate(&paths.ca_cert)
                .unwrap()
                .into(),
        ),
    )
    .unwrap();
    let listener = WsListener::bind_secure(
        "127.0.0.1:0".parse().unwrap(),
        acceptor,
        Arc::new(crate::auth::ReloadingTokenStore::load(tokens.clone()).unwrap()),
        Some(Arc::new(
            ReloadingWorkloadRegistry::load(paths.registry.clone()).unwrap(),
        )),
        super::super::AllowedOrigins::default(),
    )
    .await
    .unwrap();
    let url = format!("wss://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let token = hex::encode(TEST_TOKEN);
    let enrolled_identity = phux_dial::TlsClientIdentity::PemFiles {
        certificate: client_cert,
        private_key: client_key_path,
    };

    // A bearer refused for want of a certificate is not recorded as seen.
    let anonymous = phux_dial::TlsClientIdentity::None;
    assert!(
        mtls_attempt(&listener, &url, &token, &anonymous)
            .await
            .is_none()
    );
    let seen = crate::auth::list_credentials(&tokens);
    assert!(
        seen.as_ref()
            .is_ok_and(|all| all.iter().all(|c| c.last_seen.is_none())),
        "{seen:?}"
    );

    let admitted = mtls_attempt(&listener, &url, &token, &enrolled_identity)
        .await
        .expect("an enrolled certificate with a valid token is admitted");
    let credential = admitted.credential.as_ref().expect("workload credential");
    assert_eq!(credential.id, enrolled.id);
    assert_eq!(credential.generation, 1);
    assert_eq!(credential.scopes, ["*@global"]);
    assert_eq!(admitted.mcp_host_key.as_deref(), Some(enrolled.id.as_str()));

    assert!(
        mtls_attempt(&listener, &url, &token, &anonymous)
            .await
            .is_none(),
        "no client certificate"
    );
    let wrong_token = hex::encode([0x22; crate::auth::TOKEN_LEN]);
    assert!(
        mtls_attempt(&listener, &url, &wrong_token, &enrolled_identity)
            .await
            .is_none(),
        "the pairing token stays outer admission"
    );
    WorkloadRegistry::revoke(&paths.registry, &enrolled.id).unwrap();
    assert!(
        mtls_attempt(&listener, &url, &token, &enrolled_identity)
            .await
            .is_none(),
        "revocation applies to the next connection without a restart"
    );
}

/// A share link (`docs/remote.md#sharing-a-session-read-only`) needs no
/// client certificate on a CA-verifying WSS listener: a browser has none.
/// It is admitted as itself, with its bearer kept for live revocation.
#[tokio::test]
async fn wss_admits_a_share_link_without_a_certificate() -> Result<(), Box<dyn std::error::Error>> {
    use crate::workload::{ReloadingWorkloadRegistry, WorkloadPaths};
    let dir = tempfile::tempdir()?;
    let leaf = dir.path().join("leaf.pem");
    let leaf_key = dir.path().join("leaf-key.pem");
    crate::transport::tls::ensure_self_signed_for(&leaf, &leaf_key, &["localhost".to_owned()])?;
    let paths = WorkloadPaths::in_dir(dir.path());
    crate::workload::init_authority(&paths.ca_cert, &paths.ca_key)?;
    let tokens = dir.path().join("tokens.json");
    let key = phux_protocol::ids::SessionKey::new([7; 16]).ok_or("a nonzero key")?;
    let expires_at = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(1);
    let minted =
        crate::auth::mint_share_link(&tokens, crate::auth::LinkTo::Session(key), expires_at)?;
    let ca = crate::workload::authority_certificate(&paths.ca_cert)?.into();
    let acceptor =
        crate::transport::tls::acceptor_from_pem_with_client_ca(&leaf, &leaf_key, Some(&ca))?;
    let listener = WsListener::bind_secure(
        "127.0.0.1:0".parse()?,
        acceptor,
        Arc::new(crate::auth::ReloadingTokenStore::load(tokens)?),
        Some(Arc::new(ReloadingWorkloadRegistry::load(paths.registry)?)),
        super::super::AllowedOrigins::default(),
    )
    .await?;
    let url = format!("wss://127.0.0.1:{}", listener.local_addr()?.port());
    let anonymous = phux_dial::TlsClientIdentity::None;
    let admitted = mtls_attempt(&listener, &url, minted.secret(), &anonymous)
        .await
        .ok_or("a share link needs no certificate")?;
    assert!(
        admitted
            .credential
            .as_ref()
            .is_some_and(crate::auth::is_share_link)
    );
    assert!(admitted.bearer.is_some(), "kept for live revocation");
    Ok(())
}

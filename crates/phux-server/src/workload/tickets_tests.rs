use super::*;

fn store() -> (tempfile::TempDir, PathBuf) {
    let dir = crate::test_support::private_tempdir();
    let path = dir.path().join(TICKETS_FILE);
    (dir, path)
}

fn scopes() -> Vec<String> {
    vec!["observe,input@host".to_owned()]
}

#[test]
fn a_ticket_redeems_once_and_the_store_holds_only_its_hash() {
    let (_dir, path) = store();
    let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
    let secret = hex::decode(&minted.secret_hex).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains(&minted.secret_hex),
        "the secret is never stored"
    );
    assert!(!format!("{minted:?}").contains(&minted.secret_hex));

    let redeemed = redeem_ticket(&path, &secret).unwrap();
    assert_eq!(redeemed.id, minted.id);
    assert_eq!(redeemed.scopes, scopes());
    assert!(redeemed.credential_expires_at > Timestamp::now().as_second() + 3000);

    // Adversarial: replay of a consumed ticket.
    assert!(matches!(
        redeem_ticket(&path, &secret),
        Err(WorkloadError::NotFound(_))
    ));
}

#[test]
fn an_unknown_or_expired_ticket_is_refused_alike() {
    let (_dir, path) = store();
    let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
    assert!(matches!(
        redeem_ticket(&path, &[0_u8; TICKET_BYTES]),
        Err(WorkloadError::NotFound(_))
    ));
    // Expire it in place.
    let mut file = load(&path).unwrap();
    file.tickets[0].expires_at = Timestamp::now().as_second() - 1;
    secure_file::with_lock(&path, |held| commit(&path, &file, held)).unwrap();
    let secret = hex::decode(&minted.secret_hex).unwrap();
    assert!(matches!(
        redeem_ticket(&path, &secret),
        Err(WorkloadError::NotFound(_))
    ));
}

#[test]
fn concurrent_redemptions_of_one_ticket_admit_exactly_one() {
    let (_dir, path) = store();
    let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
    let secret = hex::decode(&minted.secret_hex).unwrap();
    let winners = std::thread::scope(|scope| {
        #[allow(
            clippy::needless_collect,
            reason = "every redeemer is spawned before any is joined"
        )]
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| redeem_ticket(&path, &secret).is_ok()))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|won| *won)
            .count()
    });
    assert_eq!(winners, 1);
}

#[test]
fn a_revoked_ticket_is_refused_and_a_spent_one_is_not_revoked() {
    let (_dir, path) = store();
    let minted = mint_satellite_ticket(&path, "sandbox", 3600, 600).unwrap();
    assert!(is_ticket_id(&minted.id), "{}", minted.id);
    assert!(revoke_ticket(&path, &minted.id).unwrap());
    assert!(!revoke_ticket(&path, &minted.id).unwrap(), "idempotent");
    let secret = hex::decode(&minted.secret_hex).unwrap();
    assert!(matches!(
        redeem_ticket(&path, &secret),
        Err(WorkloadError::NotFound(_))
    ));

    let spent = mint_satellite_ticket(&path, "sandbox", 3600, 600).unwrap();
    let redeemed = redeem_ticket(&path, &hex::decode(&spent.secret_hex).unwrap()).unwrap();
    assert_eq!(redeemed.satellite.as_deref(), Some("sandbox"));
    assert!(redeemed.scopes.is_empty());
    assert!(!revoke_ticket(&path, &spent.id).unwrap());
    assert!(matches!(
        revoke_ticket(&path, "t-00000000"),
        Err(WorkloadError::NotFound(_))
    ));
}

#[test]
fn satellite_tickets_refuse_bad_names_and_ticket_ids_are_strict() {
    let (_dir, path) = store();
    for name in ["", "a/b", "a:b", "tab\there"] {
        assert!(
            mint_satellite_ticket(&path, name, 3600, 600).is_err(),
            "{name:?}"
        );
    }
    for id in ["t-0123abcd", "t-ffffffff"] {
        assert!(is_ticket_id(id), "{id}");
    }
    for id in ["t-0123ABCD", "t-0123abc", "sha256:00", "t-0123abcde"] {
        assert!(!is_ticket_id(id), "{id}");
    }
}

/// `phux pair --confirm`: the claim waits for the person, its code is the
/// one the device derives from the ticket and its own key, a rejection
/// refuses it, and an approval issues.
#[test]
fn a_confirm_ticket_issues_only_once_its_code_is_approved() {
    let dir = crate::test_support::private_tempdir();
    let paths = super::super::WorkloadPaths {
        ca_cert: dir.path().join("workload-ca.pem"),
        ca_key: dir.path().join("workload-ca.key"),
        registry: dir.path().join("workload-keys"),
    };
    let path = tickets_path(&paths.registry);
    for approve in [false, true] {
        let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
        require_confirmation(&path, &minted.id, "bearer-1").unwrap();
        let secret = hex::decode(&minted.secret_hex).unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let csr = rcgen::CertificateParams::new(Vec::<String>::new())
            .unwrap()
            .serialize_request(&key)
            .unwrap();
        // What the device shows: its own key's SPKI, as rcgen spells it.
        let shown = phux_dial::enroll::pairing_code(
            &secret,
            &rcgen::PublicKeyData::subject_public_key_info(&key),
        );
        assert!(shown.len() == 6 && shown.bytes().all(|b| b.is_ascii_digit()));
        let issued = std::thread::scope(|scope| {
            let claim = scope.spawn(|| enroll_with_ticket(&paths, &secret, csr.der()).is_ok());
            let pending = loop {
                let found = claims(&path)
                    .unwrap()
                    .into_iter()
                    .find(|claim| claim.ticket == minted.id);
                if let Some(found) = found {
                    break found;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            assert_eq!(pending.code, shown);
            assert_eq!(pending.bearer, "bearer-1");
            assert_eq!(pending.approved, None, "the claim waits for the person");
            assert!(decide_claim(&path, &minted.id, approve).unwrap());
            claim.join().unwrap()
        });
        assert_eq!(issued, approve);
    }
}

#[test]
fn minting_refuses_bad_scopes_and_lifetimes() {
    let (_dir, path) = store();
    assert!(mint_ticket(&path, vec!["nope@global".to_owned()], 3600, 600).is_err());
    assert!(mint_ticket(&path, scopes(), 0, 600).is_err());
    assert!(mint_ticket(&path, scopes(), 3600, 0).is_err());
}

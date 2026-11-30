
use super::*;

fn store() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(
        dir.path(),
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
    )
    .unwrap();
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

#[test]
fn minting_refuses_bad_scopes_and_lifetimes() {
    let (_dir, path) = store();
    assert!(mint_ticket(&path, vec!["nope@global".to_owned()], 3600, 600).is_err());
    assert!(mint_ticket(&path, scopes(), 0, 600).is_err());
    assert!(mint_ticket(&path, scopes(), 3600, 0).is_err());
}

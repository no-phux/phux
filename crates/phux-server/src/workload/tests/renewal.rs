//! A new key in the place of an old one, which may do no more than that.

use super::*;
use crate::workload::tickets::Newcomer;

type Tested = Result<(), Box<dyn std::error::Error>>;

/// A key that was signed here and lets nobody in yet.
fn signed(paths: &WorkloadPaths) -> Result<PreparedEnrollment, WorkloadError> {
    prepare_enrollment(paths, &request(), in_an_hour())
}

fn chain(key: &PreparedEnrollment) -> &str {
    key.issued_chain_pem().unwrap_or_default()
}

/// Put `key` in the place of `old`: whether that was done now, and the
/// generation.
fn renews(
    paths: &WorkloadPaths,
    old: &PreparedEnrollment,
    key: &PreparedEnrollment,
) -> Result<(bool, u64), WorkloadError> {
    let input = [chain(key), first_of(chain(old))].concat();
    match renew(paths, &old.credential_id(), input.as_bytes())?.step {
        RenewalStep::InPlace { newly, generation } => Ok((newly, generation)),
        RenewalStep::Signed(_) => Err(WorkloadError::NotIssuedByAuthority),
    }
}

/// The certificate itself, without that of the authority.
fn first_of(chain: &str) -> &str {
    const END: &str = "-----END CERTIFICATE-----\n";
    chain.find(END).map_or(chain, |at| &chain[..at + END.len()])
}

#[test]
fn a_new_key_has_the_record_of_the_old_one() -> Tested {
    let fx = fixture();
    let registry = &fx.paths.registry;
    let other_key = signed(&fx.paths)?;
    let other = other_key.commit(registry, scopes(&["*@global"]), in_an_hour())?;
    let old_key = signed(&fx.paths)?;
    let old = old_key.commit_replacing(
        registry,
        scopes(&["observe@host"]),
        in_an_hour(),
        None,
        Some(EnrolledFor::Automation),
    )?;
    let key = signed(&fx.paths)?;
    let done = renews(&fx.paths, &old_key, &key)?;
    assert_eq!(done, (true, old.generation + 1));
    let new = key.credential_id();

    let records = WorkloadRegistry::load(registry)?;
    let ids = records.credentials().iter().map(|one| one.id.as_str());
    assert_eq!(ids.collect::<Vec<_>>(), [other.id.as_str(), &new]);
    let record = records.lookup(&new).ok_or("it does not get in")?;
    assert_eq!(record.scopes(), ["observe@host"]);
    assert_eq!(record.enrolled_for(), EnrolledFor::Automation);

    // The answer was lost, and it is asked once more.
    let again = renews(&fx.paths, &old_key, &key)?;
    assert_eq!(again, (false, done.1), "nothing is written");
    // Nobody gets the key of somebody else.
    let taken = renews(&fx.paths, &other_key, &key);
    assert!(matches!(taken, Err(WorkloadError::AlreadyRegistered(_))));

    // One revocation ends it, and nothing comes of it afterwards.
    WorkloadRegistry::revoke(registry, &new)?;
    let records = WorkloadRegistry::load(registry)?;
    assert!(records.lookup(&new).is_none() && records.lookup(&old.id).is_none());
    assert!(renews(&fx.paths, &key, &signed(&fx.paths)?).is_err());
    assert!(renews(&fx.paths, &old_key, &key).is_err());
    assert_eq!(
        WorkloadRegistry::load(registry)?.generation(),
        records.generation()
    );
    Ok(())
}

/// What ran out is what renewing is for.
#[test]
fn a_key_that_ran_out_is_renewed() -> Tested {
    let fx = fixture();
    let registry = &fx.paths.registry;
    let old = signed(&fx.paths)?;
    old.commit(registry, scopes(&["observe@host"]), in_an_hour())?;
    let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(registry)?)?;
    file["credentials"][0]["expires_at"] = (Timestamp::now().as_second() - 60).into();
    replace_with(registry, &serde_json::to_vec(&file)?, 0o600);
    let is_in = |key: &PreparedEnrollment| {
        let records = WorkloadRegistry::load(registry)?;
        Ok::<_, WorkloadError>(records.lookup(&key.credential_id()).is_some())
    };
    assert!(!is_in(&old)?);
    // This one was made for less than no time, and so would the next be.
    let new = signed(&fx.paths)?;
    assert!(renews(&fx.paths, &old, &new).is_err());
    file["credentials"][0]["expires_at"] = in_an_hour().into();
    replace_with(registry, &serde_json::to_vec(&file)?, 0o600);
    renews(&fx.paths, &old, &new)?;
    assert!(is_in(&new)?);
    Ok(())
}

/// An hour gives an hour, counted from when it is signed.
#[test]
fn a_new_key_lasts_as_long_as_the_old_one_was_made_for() -> Tested {
    const DAY: i64 = 24 * 3600;
    let fx = fixture();
    let registry = &fx.paths.registry;
    for long in [3600, 36 * 3600, 90 * DAY] {
        let ends = Timestamp::now().as_second() + long;
        let old = prepare_enrollment(&fx.paths, &request(), ends)?;
        old.commit(registry, scopes(&["observe@host"]), ends)?;
        let key = KeyPair::generate()?;
        let request = CertificateParams::default().serialize_request(&key)?;
        let id = old.credential_id();
        let input = [&request.pem()?, first_of(chain(&old))].concat();
        let is_near = |at: i64| (at - ends).abs() < 60;
        let signed = renew(&fx.paths, &id, input.as_bytes())?;
        assert!(is_near(signed.expires_at), "{long}: {signed:?}");
        let RenewalStep::Signed(new) = signed.step else {
            return Err("it has its place already".into());
        };
        // Without the old certificate, or with that of somebody else, nothing.
        for with in ["", first_of(&new)] {
            let input = [&new, with].concat();
            assert!(renew(&fx.paths, &id, input.as_bytes()).is_err());
        }
        let input = [&new, first_of(chain(&old))].concat();
        let placed = renew(&fx.paths, &id, input.as_bytes())?;
        assert!(is_near(placed.expires_at), "{long}: {placed:?}");
        let records = WorkloadRegistry::load(registry)?;
        let record = records.lookup(&placed.id).ok_or("it does not get in")?;
        assert_eq!(record.expires_at, Some(placed.expires_at));
    }
    Ok(())
}

/// Whoever invited somebody, or manages them, says how long that lasts.
#[test]
fn what_others_gave_is_not_renewed_here() -> Tested {
    let fx = fixture();
    let registry = &fx.paths.registry;
    let mut keys = Vec::new();
    for subject in ["Ana (guest)", "a guest"] {
        let guest = Newcomer {
            subject: subject.to_owned(),
            principal: EnrolledFor::Human,
        };
        let key = signed(&fx.paths)?;
        let scopes = scopes(&["observe@host"]);
        WorkloadRegistry::register_guest(registry, key.public_key(), scopes, in_an_hour(), &guest)?;
        keys.push(key);
    }
    let share = signed(&fx.paths)?;
    share.commit_share(registry, &scopes(&["read@share:notes"]), in_an_hour())?;
    let managed = signed(&fx.paths)?;
    managed.commit(registry, scopes(&["*@global"]), in_an_hour())?;
    keys.extend([share, managed]);
    let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(registry)?)?;
    file["credentials"][3]["managed"] = "no-phux".into();
    replace_with(registry, &serde_json::to_vec(&file)?, 0o600);
    let before = std::fs::read(registry)?;
    for key in &keys {
        let refused = renews(&fx.paths, key, &signed(&fx.paths)?);
        assert!(
            matches!(refused, Err(WorkloadError::CannotRenew(_))),
            "{refused:?}"
        );
    }
    assert_eq!(std::fs::read(registry)?, before);
    Ok(())
}

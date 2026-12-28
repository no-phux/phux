//! A new key in the place of an old one, which may do no more than that.

use super::*;
use crate::workload::tickets::Newcomer;

type Tested = Result<(), Box<dyn std::error::Error>>;

/// A key that was signed here and lets nobody in yet.
fn signed(paths: &WorkloadPaths) -> Result<PreparedEnrollment, WorkloadError> {
    prepare_enrollment(paths, &request(), in_an_hour())
}

fn renews(
    paths: &WorkloadPaths,
    id: &str,
    key: &PreparedEnrollment,
) -> Result<RegisteredCredential, WorkloadError> {
    key.commit_renewing(&paths.registry, id, in_an_hour())
}

#[test]
fn a_new_key_has_the_record_of_the_old_one() -> Tested {
    let fx = fixture();
    let registry = &fx.paths.registry;
    let (_, other) = enroll(&fx.paths, &["*@global"]);
    let old = signed(&fx.paths)?.commit_replacing(
        registry,
        scopes(&["observe@host"]),
        in_an_hour(),
        None,
        Some(EnrolledFor::Automation),
    )?;
    let key = signed(&fx.paths)?;
    let new = renews(&fx.paths, &old.id, &key)?;
    assert_eq!((new.generation, new.replaced), (old.generation + 1, true));

    let records = WorkloadRegistry::load(registry)?;
    let ids = records.credentials().iter().map(|one| one.id.as_str());
    assert_eq!(ids.collect::<Vec<_>>(), [other.id.as_str(), &new.id]);
    let record = records.lookup(&new.id).ok_or("it does not get in")?;
    assert_eq!(record.scopes(), ["observe@host"]);
    assert_eq!(record.enrolled_for(), EnrolledFor::Automation);

    // The answer was lost, and it is asked once more.
    let again = renews(&fx.paths, &old.id, &key)?;
    assert_eq!(
        (again.generation, again.replaced),
        (new.generation, false),
        "nothing is written"
    );
    // Nobody gets the key of somebody else.
    let taken = renews(&fx.paths, &other.id, &key);
    assert!(matches!(taken, Err(WorkloadError::AlreadyRegistered(_))));

    // One revocation ends it, and nothing comes of it afterwards.
    WorkloadRegistry::revoke(registry, &new.id)?;
    let records = WorkloadRegistry::load(registry)?;
    assert!(records.lookup(&new.id).is_none() && records.lookup(&old.id).is_none());
    for (id, key) in [(&new.id, signed(&fx.paths)?), (&old.id, key)] {
        assert!(renews(&fx.paths, id, &key).is_err());
        assert!(WorkloadRegistry::check_renewable(registry, id).is_err());
    }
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
    let (_, old) = enroll(&fx.paths, &["observe@host"]);
    let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(registry)?)?;
    file["credentials"][0]["expires_at"] = (Timestamp::now().as_second() - 60).into();
    replace_with(registry, &serde_json::to_vec(&file)?, 0o600);
    assert!(WorkloadRegistry::load(registry)?.lookup(&old.id).is_none());
    let new = renews(&fx.paths, &old.id, &signed(&fx.paths)?)?;
    assert!(WorkloadRegistry::load(registry)?.lookup(&new.id).is_some());
    Ok(())
}

/// Whoever invited somebody, or manages them, says how long that lasts.
#[test]
fn what_others_gave_is_not_renewed_here() -> Tested {
    let fx = fixture();
    let registry = &fx.paths.registry;
    let mut ids = Vec::new();
    for subject in ["Ana (guest)", "a guest"] {
        let guest = Newcomer {
            subject: subject.to_owned(),
            principal: EnrolledFor::Human,
        };
        let key = signed(&fx.paths)?;
        let scopes = scopes(&["observe@host"]);
        let made = WorkloadRegistry::register_guest(
            registry,
            key.public_key(),
            scopes,
            in_an_hour(),
            &guest,
        )?;
        ids.push(made.id);
    }
    let share =
        signed(&fx.paths)?.commit_share(registry, &scopes(&["read@share:notes"]), in_an_hour())?;
    ids.push(share.id);
    ids.push(enroll(&fx.paths, &["*@global"]).1.id);
    let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(registry)?)?;
    file["credentials"][3]["managed"] = "no-phux".into();
    replace_with(registry, &serde_json::to_vec(&file)?, 0o600);
    let before = std::fs::read(registry)?;
    for id in &ids {
        let refused = renews(&fx.paths, id, &signed(&fx.paths)?);
        assert!(
            matches!(refused, Err(WorkloadError::CannotRenew(_))),
            "{refused:?}"
        );
    }
    assert_eq!(std::fs::read(registry)?, before);
    Ok(())
}

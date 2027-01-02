use super::*;
use crate::commands::doctor::Status;

type Tested = Result<(), Box<dyn std::error::Error>>;

/// An unloadable (pre-versioned) store fails and names the remedy.
#[test]
fn an_unloadable_credential_store_fails_and_names_the_fix() -> Tested {
    let dir = tempfile::tempdir()?;
    let store = dir.path().join("remote-tokens");

    assert_eq!(token_store_check(&store, None).status, Status::Pass);

    std::fs::write(&store, "deadbeef\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o600))?;
    }
    let legacy = phux_edge::auth::ReloadingTokenStore::load(store.clone())
        .expect_err("a pre-versioned store must refuse to load");

    let check = token_store_check(&store, Some(legacy));
    assert_eq!(
        check.status,
        Status::Fail,
        "a store that admits no device is a failure, not a warning"
    );
    assert!(
        check.detail.contains("remote listener"),
        "the detail must say what was lost, not just that a file is bad: {}",
        check.detail
    );
    let hint = check.hint.ok_or("a failure must carry a remedy")?;
    assert!(
        hint.contains("remove") && hint.contains("phux pair"),
        "the remedy for a pre-versioned store must say to remove it and pair again: {hint}"
    );
    assert!(
        hint.contains("restart") || hint.contains("upgrade"),
        "a server that predates lenient loading needs a restart to re-bind: {hint}"
    );
    Ok(())
}

/// `workload-authority` fingerprints the CA and reports the registry
/// generation, never naming the CA private key.
#[test]
fn workload_authority_reports_fingerprint_and_generation() -> Tested {
    let dir = tempfile::tempdir()?;
    let ca = dir.path().join("workload-ca.pem");
    let key = dir.path().join("workload-ca.key");
    let registry = dir.path().join("workload-keys");

    let missing = workload_authority_check(&ca, &registry);
    assert_eq!(missing.status, Status::Pass);
    assert!(
        missing.detail.contains("not initialized"),
        "{}",
        missing.detail
    );

    let status = phux_edge::workload::init_authority(&ca, &key)?;
    let fresh = workload_authority_check(&ca, &registry);
    assert_eq!(fresh.status, Status::Pass);
    assert!(
        fresh.detail.contains(&status.fingerprint),
        "{}",
        fresh.detail
    );
    assert!(fresh.detail.contains("generation 0"), "{}", fresh.detail);
    assert!(
        !fresh.detail.contains("workload-ca.key"),
        "{}",
        fresh.detail
    );

    // World-readable: refused, as the server would refuse it.
    std::fs::write(&registry, "{}")?;
    let broken = workload_authority_check(&ca, &registry);
    assert_eq!(broken.status, Status::Fail);
    assert!(
        !broken.detail.contains("workload-ca.key"),
        "{}",
        broken.detail
    );
    Ok(())
}

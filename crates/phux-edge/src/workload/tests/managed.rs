//! `sync-managed`: one organization's records, and nothing else.

use rcgen::PublicKeyData as _;

use super::*;

const ORG: &str = "no-phux";

#[test]
fn a_leaf_that_does_not_chain_to_the_roots_refuses_the_document() {
    let fx = fixture();
    let org = TestOrg::new(ORG);
    let foreign = TestOrg::new("elsewhere").leaf(&KeyPair::generate().unwrap());
    let ours = org.leaf(&KeyPair::generate().unwrap());
    let error = WorkloadRegistry::sync_managed(
        &fx.paths.registry,
        ORG,
        &org.document(&[
            managed_entry(&ours, &["*@global"]),
            managed_entry(&foreign, &["*@global"]),
        ]),
    )
    .unwrap_err();
    assert!(
        matches!(error, WorkloadError::NotIssuedByOrg { index: 2 }),
        "{error}"
    );
    assert!(!fx.paths.registry.exists(), "nothing was written");
    assert!(!org_roots_dir(&fx.paths.registry).exists());
}

#[test]
fn a_key_enrolled_outside_the_organization_is_never_taken_over() {
    let fx = fixture();
    let org = TestOrg::new(ORG);
    let key = KeyPair::generate().unwrap();
    WorkloadRegistry::register(
        &fx.paths.registry,
        &key.subject_public_key_info(),
        scopes(&["observe@global"]),
        None,
    )
    .unwrap();
    let error = WorkloadRegistry::sync_managed(
        &fx.paths.registry,
        ORG,
        &org.document(&[managed_entry(&org.leaf(&key), &["*@global"])]),
    )
    .unwrap_err();
    assert!(
        matches!(error, WorkloadError::AlreadyRegistered(_)),
        "{error}"
    );
}

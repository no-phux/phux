use super::authority::{check_certificate, proposed_epoch};
use super::{Activation, AuthorityRow};
use crate::error::{ActivationRefusal, Error};
use crate::id::{AuthorityEpoch, CoordinatorId, IncarnationId};
use crate::witness::{ActivationRequest, AuthorityWitness, LocalWitness, MAX_CERTIFICATE_SECS};

#[test]
fn proposed_epoch_exceeds_both_store_and_witness() -> Result<(), Error> {
    let coordinator_id = CoordinatorId::generate()?;
    let witness = LocalWitness::new()?;
    let empty = AuthorityRow {
        coordinator_id,
        activation: None,
    };
    let first = proposed_epoch(&empty, &witness, coordinator_id)?;
    assert_eq!(first.get(), 1);
    let stored = AuthorityRow {
        coordinator_id,
        activation: Some(Activation {
            epoch: AuthorityEpoch::new(7)?,
            sequence: 2,
            fencing_token_sha256: [3; 32],
            expires_at: 100,
        }),
    };
    assert_eq!(proposed_epoch(&stored, &witness, coordinator_id)?.get(), 8);
    let request = ActivationRequest {
        coordinator_id,
        authority_epoch: AuthorityEpoch::new(4)?,
        incarnation_id: IncarnationId::generate()?,
    };
    let certified = witness.activate(&request, 10)?;
    assert_eq!(certified.expires_at, 10 + MAX_CERTIFICATE_SECS);
    assert!(certified.certifies(&request));
    assert!(check_certificate(&certified, &request, 10, None).is_ok());
    assert!(matches!(
        check_certificate(&certified, &request, 10, Some(1)),
        Err(Error::ActivationRefused(
            ActivationRefusal::CertificateMismatch
        ))
    ));
    assert!(matches!(
        check_certificate(&certified, &request, certified.expires_at, None),
        Err(Error::ActivationRefused(
            ActivationRefusal::CertificateExpired
        ))
    ));
    let mut other = request;
    other.incarnation_id = IncarnationId::generate()?;
    assert!(matches!(
        check_certificate(&certified, &other, 10, None),
        Err(Error::ActivationRefused(
            ActivationRefusal::CertificateMismatch
        ))
    ));
    Ok(())
}

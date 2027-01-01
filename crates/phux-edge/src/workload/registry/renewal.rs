//! A new key in the place of an old one.

use std::path::Path;

use jiff::Timestamp;
use rustls::pki_types::CertificateDer;

use super::WorkloadRegistry;
use crate::secure_file;
use crate::workload::enrollment::is_issued_by_authority;
use crate::workload::tickets::names_a_guest;
use crate::workload::{
    ClientMaterial, CredentialKind, WorkloadCredential, WorkloadError, WorkloadPaths,
    credential_id, is_canonical_credential_id, prepare_enrollment, subject_public_key_info,
    validate_expiry,
};

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

/// How long a key lasts whose record has no end.
const NO_END: i64 = 90 * DAY;

/// What became of a key that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renewal {
    /// The id of the new key.
    pub id: String,
    /// When it runs out (Unix seconds).
    pub expires_at: i64,
    /// How far it is.
    pub step: RenewalStep,
}

/// How far a new key is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenewalStep {
    /// Its certificate and the authority's (PEM). It lets nobody in yet.
    Signed(String),
    /// It is in the place of the old one.
    InPlace {
        /// Whether that was done just now, and not before.
        newly: bool,
        /// The registry's generation.
        generation: u64,
    },
}

/// Renew the credential `id`, in two steps. `input` is PEM: a signing request,
/// or the certificate that was made for one, and after it the certificate that
/// is replaced.
///
/// A request is signed and changes nothing. A certificate gets its key into the
/// record of `id`. The new key lasts as long as the old one was made for,
/// counted from when it was signed.
///
/// # Errors
///
/// [`WorkloadError::CannotRenew`] with the reason, an unknown id, bad material,
/// or a store failure.
pub fn renew(paths: &WorkloadPaths, id: &str, input: &[u8]) -> Result<Renewal, WorkloadError> {
    if !is_canonical_credential_id(id) {
        return Err(WorkloadError::InvalidCredentialId);
    }
    let registry = WorkloadRegistry::load(&paths.registry)?;
    let found = registry.renewable(id);
    if let Err(why @ WorkloadError::CannotRenew(_)) = found {
        return Err(why);
    }
    let (material, old) = ClientMaterial::with_the_replaced(input)?;
    if credential_id(&subject_public_key_info(old.as_ref())?) != id {
        return Err(WorkloadError::CannotRenew(
            "is not the one of the certificate that came with the request",
        ));
    }
    let old = signed_at(&old, |at| is_issued_by_authority(paths, &old, at))?;
    match &material {
        ClientMaterial::Request(_) => {
            let record = &registry.credentials[found?];
            let expires_at = Timestamp::now().as_second() + made_for(old, record.expires_at);
            let signed = prepare_enrollment(paths, &material, expires_at)?;
            let chain = signed.issued_chain_pem().unwrap_or_default().to_owned();
            Ok(Renewal {
                id: signed.credential_id(),
                expires_at,
                step: RenewalStep::Signed(chain),
            })
        }
        ClientMaterial::Certificate { leaf, .. } => {
            let new = signed_at(leaf, |at| is_issued_by_authority(paths, leaf, at))?;
            let key = subject_public_key_info(leaf.as_ref())?;
            put_in_place(&paths.registry, id, &key, |end| new + made_for(old, end))
        }
    }
}

/// Put `public_key` in the place of the key of `id`, in one locked write.
///
/// The record stays the one it was, with its scopes, its name and its kind,
/// so there is never a second one that outlives its revocation. The old key
/// is nobody's from then on, and its connections end. Asked once more, as
/// after an answer that was lost, it changes nothing.
fn put_in_place(
    path: &Path,
    id: &str,
    public_key: &[u8],
    ends: impl FnOnce(Option<i64>) -> i64,
) -> Result<Renewal, WorkloadError> {
    let new = credential_id(public_key);
    secure_file::with_lock(path, |held| {
        let mut registry = WorkloadRegistry::load(path)?;
        let at = match registry.renewable(id) {
            Err(why @ WorkloadError::NotFound(_)) => return registry.has(&new).ok_or(why),
            found => found?,
        };
        if registry.credentials.iter().any(|one| one.id == new) {
            return Err(WorkloadError::AlreadyRegistered(new));
        }
        let record = &mut registry.credentials[at];
        let expires_at = ends(record.expires_at);
        validate_expiry(expires_at)?;
        record.id.clone_from(&new);
        record.public_key = public_key.to_vec();
        record.expires_at = Some(expires_at);
        registry.commit(path, held)?;
        Ok(Renewal {
            id: new,
            expires_at,
            step: RenewalStep::InPlace {
                newly: true,
                generation: registry.generation,
            },
        })
    })
}

impl WorkloadRegistry {
    /// The key `id`, if it gets somebody in: it is in its place already.
    fn has(&self, id: &str) -> Option<Renewal> {
        let record = self.lookup(id)?;
        Some(Renewal {
            id: id.to_owned(),
            expires_at: record.expires_at?,
            step: RenewalStep::InPlace {
                newly: false,
                generation: self.generation,
            },
        })
    }

    /// Where the record of `id` is, if it can be given a new key.
    fn renewable(&self, id: &str) -> Result<usize, WorkloadError> {
        let at = self.credentials.iter().position(|one| one.id == id);
        let at = at.ok_or_else(|| WorkloadError::NotFound(id.to_owned()))?;
        why_not(&self.credentials[at]).map_or(Ok(at), |why| Err(WorkloadError::CannotRenew(why)))
    }
}

/// When this authority signed `certificate`, whose dates begin a day earlier.
/// One that ran out since is as good: `is_ours` is asked of that time.
fn signed_at(
    certificate: &CertificateDer<'_>,
    is_ours: impl FnOnce(i64) -> Result<bool, WorkloadError>,
) -> Result<i64, WorkloadError> {
    let (_, parsed) = x509_parser::parse_x509_certificate(certificate.as_ref())
        .map_err(|_| WorkloadError::NotIssuedByAuthority)?;
    let at = parsed.validity().not_before.timestamp() + DAY;
    if is_ours(at)? {
        Ok(at)
    } else {
        Err(WorkloadError::CannotRenew(
            "has a certificate from a different workload authority",
        ))
    }
}

/// How long a key was made for that was signed `at` and has that `end`.
///
/// A certificate from before the second was kept has the midnight before, up to
/// a day too early. Those keys were made for whole days, or for less than two:
/// then an hour is what they get.
const fn made_for(at: i64, end: Option<i64>) -> i64 {
    let Some(end) = end else {
        return NO_END;
    };
    let most = end - at;
    if at % DAY != 0 || most < HOUR {
        most
    } else if most < 2 * DAY {
        HOUR
    } else {
        most / DAY * DAY
    }
}

/// Why nothing is renewed from it. One that ran out can be: that is what
/// renewing is for.
fn why_not(credential: &WorkloadCredential) -> Option<&'static str> {
    if credential.revoked_at.is_some() {
        return Some("was revoked, so there is nothing to renew");
    }
    if credential.managed.is_some() {
        return Some("is managed by an organization, which renews it");
    }
    if !matches!(credential.kind(), CredentialKind::Terminal { .. }) {
        return Some("is not one that uses terminals, and only those are renewed");
    }
    credential
        .subject
        .as_deref()
        .is_some_and(names_a_guest)
        .then_some("came by a link, which says how long it lasts; it takes a new link")
}

#[cfg(test)]
mod tests {
    use super::{DAY, HOUR, NO_END, made_for};

    #[test]
    fn a_new_key_is_made_for_as_long_as_the_old_one() {
        let midnight = 20_000 * DAY;
        let noon = midnight + 12 * HOUR;
        for long in [60, HOUR, 36 * HOUR, 90 * DAY] {
            assert_eq!(made_for(noon, Some(noon + long)), long);
        }
        // The certificate has only the day of these.
        for hour in [0, 12, 23] {
            let signed = midnight + hour * HOUR + 1;
            for long in [HOUR, 5 * DAY, 90 * DAY] {
                assert_eq!(made_for(midnight, Some(signed + long)), long);
            }
        }
        assert_eq!(made_for(noon, None), NO_END);
    }
}

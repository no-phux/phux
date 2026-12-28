//! A new key in the place of an old one.

use std::path::Path;

use super::{RegisteredCredential, WorkloadRegistry};
use crate::secure_file;
use crate::workload::tickets::names_a_guest;
use crate::workload::{
    CredentialKind, WorkloadCredential, WorkloadError, credential_id, is_canonical_credential_id,
    validate_expiry,
};

impl WorkloadRegistry {
    /// Whether the credential `id` can be given a new key.
    ///
    /// # Errors
    ///
    /// [`WorkloadError::CannotRenew`] with the reason, an unknown or
    /// non-canonical id, or a registry that can't be read.
    pub fn check_renewable(path: &Path, id: &str) -> Result<(), WorkloadError> {
        Self::load(path)?.renewable(id).map(drop)
    }

    /// Put `public_key` in the place of the key of `id`, in one locked write.
    ///
    /// The record stays the one it was, with its scopes, its name and its kind,
    /// so there is never a second one that outlives its revocation. The old key
    /// is nobody's from then on, and its connections end. Asked once more, as
    /// after an answer that was lost, it changes nothing.
    pub(crate) fn renew(
        path: &Path,
        id: &str,
        public_key: &[u8],
        expires_at: i64,
    ) -> Result<RegisteredCredential, WorkloadError> {
        validate_expiry(expires_at)?;
        let new = credential_id(public_key);
        secure_file::with_lock(path, |held| {
            let mut registry = Self::load(path)?;
            let is_there = registry.credentials.iter().any(|one| one.id == new);
            let at = match registry.renewable(id) {
                Err(WorkloadError::NotFound(_)) if registry.lookup(&new).is_some() => {
                    return Ok(RegisteredCredential {
                        id: new.clone(),
                        generation: registry.generation,
                        replaced: false,
                    });
                }
                found => found?,
            };
            if is_there {
                return Err(WorkloadError::AlreadyRegistered(new.clone()));
            }
            let record = &mut registry.credentials[at];
            record.id.clone_from(&new);
            record.public_key = public_key.to_vec();
            record.expires_at = Some(expires_at);
            registry.commit(path, held)?;
            Ok(RegisteredCredential {
                id: new.clone(),
                generation: registry.generation,
                replaced: true,
            })
        })
    }

    /// Where the record of `id` is, if it can be given a new key.
    fn renewable(&self, id: &str) -> Result<usize, WorkloadError> {
        if !is_canonical_credential_id(id) {
            return Err(WorkloadError::InvalidCredentialId);
        }
        let at = self.credentials.iter().position(|one| one.id == id);
        let at = at.ok_or_else(|| WorkloadError::NotFound(id.to_owned()))?;
        why_not(&self.credentials[at]).map_or(Ok(at), |why| Err(WorkloadError::CannotRenew(why)))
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

//! One workload credential: a terminal ceiling, a satellite name, or share
//! grants. The three kinds share no authority.

use jiff::Timestamp;
use phux_protocol::scope::TerminalScopeSet;
use phux_protocol::share::ShareScope;

use super::validate::parse_ceiling;
use super::{EnrolledFor, WorkloadError, WorkloadRegistry};

/// What one workload credential is. The variants share no authority: a
/// [`CredentialKind::Share`] grant is not a terminal ceiling and not a
/// satellite name, and a terminal ceiling never carries a share grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialKind {
    /// A terminal-endpoint credential and the scope ceiling it may use.
    Terminal {
        /// Registry scope strings ([`phux_protocol::scope::ScopeGrant::parse`]).
        ceiling: Vec<String>,
    },
    /// A satellite credential (`docs/remote.md#linking-machines`, ADR-0182).
    /// Admitted on the satellite and coordination ALPNs. A positive full-join
    /// marker also admits it on the share ALPN; mail-only has no marker.
    Satellite {
        /// The satellite name.
        name: String,
    },
    /// A folder-scoped share grant. Every scope names the same share folder.
    /// Admitted on the share ALPN only: the terminal, satellite, and
    /// coordination ALPNs refuse it.
    Share {
        /// The grants, each already checked against the share grammar.
        scopes: Vec<ShareScope>,
    },
}

/// A workload credential id (`sha256:` and 64 lowercase hexadecimal digits).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CredentialId(String);

impl CredentialId {
    pub(crate) const fn new(id: String) -> Self {
        Self(id)
    }

    /// The id as text.
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CredentialId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for CredentialId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// A workload credential: one public key and exactly one [`CredentialKind`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkloadCredential {
    /// `sha256:` identifier derived from the raw public key.
    pub id: String,
    /// Raw public key (DER `SubjectPublicKeyInfo`), lowercase hex on disk.
    pub public_key: Vec<u8>,
    /// Terminal ceiling, satellite name, or share grants. Never more than one.
    pub kind: CredentialKind,
    /// Absolute Unix expiry, if any. A share grant has one, within twelve
    /// hours. A named share-only machine lasts until revoked and has none.
    pub expires_at: Option<i64>,
    /// Revocation time, if revoked.
    pub revoked_at: Option<i64>,
    /// Who it was enrolled for, as recorded; `None` for a record that
    /// predates the field ([`Self::enrolled_for`] infers it).
    pub recorded_for: Option<EnrolledFor>,
    /// The person or agent the key belongs to, when known.
    pub subject: Option<String>,
    /// The organization that manages this record
    /// (`docs/security.md#managed-by-an-organization`): admitted without a
    /// pairing bearer, and replaced only by that organization's sync.
    pub managed: Option<String>,
}

impl WorkloadCredential {
    /// The kind, matched explicitly by every admission path.
    #[must_use]
    pub const fn kind(&self) -> &CredentialKind {
        &self.kind
    }

    /// The terminal scope ceiling. Empty unless `kind` is
    /// [`CredentialKind::Terminal`].
    #[must_use]
    pub fn scopes(&self) -> &[String] {
        match &self.kind {
            CredentialKind::Terminal { ceiling } => ceiling,
            CredentialKind::Satellite { .. } | CredentialKind::Share { .. } => &[],
        }
    }

    /// The satellite name, only for [`CredentialKind::Satellite`].
    #[must_use]
    pub fn satellite(&self) -> Option<&str> {
        match &self.kind {
            CredentialKind::Satellite { name } => Some(name),
            CredentialKind::Terminal { .. } | CredentialKind::Share { .. } => None,
        }
    }

    /// The share grants, only for [`CredentialKind::Share`].
    #[must_use]
    pub fn share_scopes(&self) -> &[ShareScope] {
        match &self.kind {
            CredentialKind::Share { scopes } => scopes,
            CredentialKind::Terminal { .. } | CredentialKind::Satellite { .. } => &[],
        }
    }

    /// Replace the terminal ceiling. A satellite or share credential has none.
    pub(crate) fn replace_terminal_ceiling(
        &mut self,
        ceiling: Vec<String>,
    ) -> Result<(), WorkloadError> {
        match &mut self.kind {
            CredentialKind::Terminal { ceiling: slot } => {
                *slot = ceiling;
                Ok(())
            }
            CredentialKind::Satellite { .. } | CredentialKind::Share { .. } => {
                Err(WorkloadError::Malformed(
                    "only a terminal credential has a scope ceiling".to_owned(),
                ))
            }
        }
    }

    /// Who it was enrolled for: as recorded, else
    /// [`EnrolledFor::by_ceiling`].
    #[must_use]
    pub fn enrolled_for(&self) -> EnrolledFor {
        self.recorded_for
            .unwrap_or_else(|| EnrolledFor::by_ceiling(self.scopes()))
    }

    /// Neither revoked nor expired at Unix time `now`.
    #[must_use]
    pub fn is_active_at(&self, now: i64) -> bool {
        self.revoked_at.is_none() && self.expires_at.is_none_or(|expires| expires > now)
    }

    /// The scope ceiling as one canonical set (`docs/remote.md#who-can-do-what`).
    ///
    /// # Errors
    ///
    /// As [`crate::workload::validate_scopes`]. A record in a loaded snapshot always
    /// parses, because loading validated it.
    pub fn ceiling(&self) -> Result<TerminalScopeSet, WorkloadError> {
        match &self.kind {
            CredentialKind::Terminal { ceiling } => parse_ceiling(ceiling),
            CredentialKind::Satellite { .. } | CredentialKind::Share { .. } => {
                Err(WorkloadError::NoScopes)
            }
        }
    }

    /// The connection attestation for a TLS peer admitted under this
    /// credential from `registry`, stamped with that snapshot's instance id
    /// and generation.
    #[must_use]
    pub fn authenticated(
        &self,
        registry: &WorkloadRegistry,
    ) -> crate::auth::AuthenticatedCredential {
        crate::auth::AuthenticatedCredential {
            id: self.id.clone(),
            principal: self.id.clone(),
            scopes: self.scopes().to_vec(),
            issued_at: Timestamp::now(),
            expires_at: self
                .expires_at
                .and_then(|seconds| Timestamp::from_second(seconds).ok()),
            generation: registry.generation(),
            registry_instance: registry.instance_id().map(str::to_owned),
            subject: self.subject.clone(),
            managed: self.managed.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CredentialKind, WorkloadCredential};

    fn credential(expires_at: Option<i64>) -> WorkloadCredential {
        WorkloadCredential {
            id: "sha256:ab".to_owned(),
            public_key: vec![1],
            kind: CredentialKind::Terminal {
                ceiling: Vec::new(),
            },
            expires_at,
            revoked_at: None,
            recorded_for: None,
            subject: None,
            managed: None,
        }
    }

    #[test]
    fn a_past_expiry_is_not_active() {
        let credential = credential(Some(50));
        assert!(
            !credential.is_active_at(50),
            "an expiry equal to now has passed"
        );
        assert!(!credential.is_active_at(51), "a later instant has passed");
        assert!(credential.is_active_at(49));
    }
}

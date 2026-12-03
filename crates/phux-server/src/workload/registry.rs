//! The registry file format, validated snapshots, and credential lookup.

use std::io;
use std::path::Path;

use jiff::Timestamp;
use phux_protocol::share::ShareScope;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use super::validate::share_scopes;
use super::{
    CredentialId, CredentialKind, EnrolledFor, STORE_VERSION, WorkloadCredential, WorkloadError,
    credential_id, decode_lower_hex, subject_public_key_info, validate_org_name,
    validate_satellite_name, validate_scopes, validate_subject,
};
use crate::secure_file::{self, FileRole};

mod grants;
mod managed;
mod paired;
mod registration;

pub use grants::ScopeChange;
pub use managed::ManagedSync;
pub use paired::enrolled_scopes;

/// Result of an explicit legacy paired-device permission repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairedDeviceRepair {
    /// Registry generation after the operation.
    pub generation: u64,
    /// Whether the legacy ceiling was replaced; false on a repeat.
    pub updated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryFile {
    version: u32,
    /// Random id minted by the file's first write and kept thereafter; with
    /// `generation` it names one registry state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    /// Advanced by every committed write; absent in files that predate it.
    #[serde(default)]
    generation: u64,
    credentials: Vec<RegistryRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryRecord {
    id: String,
    public_key: String,
    scopes: Vec<String>,
    expires_at: Option<i64>,
    revoked_at: Option<i64>,
    /// Who the credential was enrolled for; absent in records that predate
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    principal: Option<EnrolledFor>,
    /// The satellite name, on a satellite credential only (ADR-0182), so a
    /// registry with none stays readable by readers that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    satellite: Option<String>,
    /// Share-grant grammar, on a share credential only. Absent on every
    /// other record, so a registry with none stays readable by readers that
    /// predate it. A reader that does not know the field refuses the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    share: Vec<String>,
    /// The person or agent the key belongs to, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    /// The organization that manages the record (`phux workload
    /// sync-managed`); absent for every record this host enrolled itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    managed: Option<String>,
}

/// A validated snapshot of the workload-key registry.
#[derive(Debug, Clone)]
pub struct WorkloadRegistry {
    credentials: Vec<WorkloadCredential>,
    instance: Option<String>,
    generation: u64,
}

/// A credential committed by [`WorkloadRegistry::register`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredCredential {
    /// Its public-key-derived id.
    pub id: String,
    /// The registry generation the commit produced.
    pub generation: u64,
    /// Whether the commit also revoked the credential it replaced
    /// (`WorkloadRegistry::register_replacing`); `false` when none was named,
    /// or the named one was absent or already revoked.
    pub replaced: bool,
}

/// The result of [`WorkloadRegistry::revoke`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revocation {
    /// The registry generation after the call.
    pub generation: u64,
    /// Unix time the credential is revoked from.
    pub revoked_at: i64,
    /// `false` when it was already revoked (nothing was written).
    pub newly_revoked: bool,
}

impl WorkloadRegistry {
    /// Load a registry strictly: an owner-only, stable, valid file. A missing
    /// file is an empty authority snapshot.
    ///
    /// # Errors
    ///
    /// Any [`WorkloadError`] reading or validating the file.
    pub fn load(path: &Path) -> Result<Self, WorkloadError> {
        match secure_file::read_stable(path, FileRole::Registry)? {
            None => Ok(Self::empty()),
            Some((_, raw)) => Self::from_bytes(&raw),
        }
    }

    /// Parse and validate one registry image. One invalid record makes the
    /// whole image malformed (`docs/remote.md#who-can-connect`).
    ///
    /// # Errors
    ///
    /// [`WorkloadError::Malformed`] or [`WorkloadError::InvalidScope`].
    pub fn from_bytes(raw: &[u8]) -> Result<Self, WorkloadError> {
        let file: RegistryFile = serde_json::from_slice(raw)
            .map_err(|error| WorkloadError::Malformed(error.to_string()))?;
        if file.version != STORE_VERSION {
            return Err(WorkloadError::Malformed(format!(
                "unsupported version {}",
                file.version
            )));
        }
        if file
            .instance
            .as_deref()
            .is_some_and(|id| !Self::is_instance_id(id))
        {
            return Err(WorkloadError::Malformed(
                "the registry instance id is not 32 lowercase hexadecimal digits".to_owned(),
            ));
        }
        let mut credentials: Vec<WorkloadCredential> = Vec::with_capacity(file.credentials.len());
        for record in &file.credentials {
            let credential = credential_from_record(record)?;
            if credentials.iter().any(|seen| seen.id == credential.id) {
                return Err(WorkloadError::Malformed(
                    "a credential id appears twice".to_owned(),
                ));
            }
            credentials.push(credential);
        }
        Ok(Self {
            credentials,
            instance: file.instance,
            generation: file.generation,
        })
    }

    /// An empty authority snapshot.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            credentials: Vec::new(),
            instance: None,
            generation: 0,
        }
    }

    /// The generation of the registry file this snapshot was read from
    /// (`0` for an empty or pre-generation snapshot). Meaningful only
    /// together with [`Self::instance_id`].
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The file's instance id (`None` if empty or not yet rewritten). Key
    /// derived state on `(instance_id, generation)`.
    #[must_use]
    pub fn instance_id(&self) -> Option<&str> {
        self.instance.as_deref()
    }

    /// A fresh random instance id: 16 bytes, as lowercase hex.
    fn fresh_instance_id() -> Result<String, WorkloadError> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
        Ok(hex::encode(bytes))
    }

    fn is_instance_id(id: &str) -> bool {
        id.len() == 32
            && id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }

    /// Every record, active or not, in file order.
    #[must_use]
    pub fn credentials(&self) -> &[WorkloadCredential] {
        &self.credentials
    }

    /// Find an active terminal credential by its public-key-derived id.
    ///
    /// The match is [`CredentialKind::Terminal`] explicitly. A satellite
    /// credential and a share credential are not terminal credentials, so
    /// every terminal admission path that reads the registry through here
    /// refuses them.
    #[must_use]
    pub fn lookup(&self, id: &str) -> Option<&WorkloadCredential> {
        self.find_active(id)
            .filter(|credential| matches!(credential.kind(), CredentialKind::Terminal { .. }))
    }

    /// Find an active terminal credential by a verified TLS leaf's public
    /// key. Same match as [`Self::lookup`]: only [`CredentialKind::Terminal`].
    #[must_use]
    pub(crate) fn lookup_certificate(&self, certificate: &[u8]) -> Option<&WorkloadCredential> {
        let public_key = subject_public_key_info(certificate).ok()?;
        self.find_active(&credential_id(&public_key))
            .filter(|credential| matches!(credential.kind(), CredentialKind::Terminal { .. }))
    }

    /// Find an active satellite credential by its id (ADR-0182).
    #[must_use]
    pub fn lookup_satellite(&self, id: &str) -> Option<&WorkloadCredential> {
        self.find_active(id)
            .filter(|credential| matches!(credential.kind(), CredentialKind::Satellite { .. }))
    }

    /// Find an active satellite credential by a verified TLS leaf's public
    /// key (ADR-0182).
    #[must_use]
    pub(crate) fn lookup_satellite_certificate(
        &self,
        certificate: &[u8],
    ) -> Option<&WorkloadCredential> {
        let public_key = subject_public_key_info(certificate).ok()?;
        self.lookup_satellite(&credential_id(&public_key))
    }

    /// Find an active share credential by its id.
    #[must_use]
    pub(crate) fn lookup_share(&self, id: &str) -> Option<&WorkloadCredential> {
        self.find_active(id)
            .filter(|credential| matches!(credential.kind(), CredentialKind::Share { .. }))
    }

    /// Find an active share credential by a verified TLS leaf's public key.
    ///
    /// The scopes are those still current at `now`. An expired grant is
    /// absent here even when the record is otherwise active, and a terminal
    /// or satellite credential is never returned.
    #[must_use]
    pub(crate) fn lookup_share_certificate(
        &self,
        certificate: &[u8],
    ) -> Option<(CredentialId, Vec<ShareScope>)> {
        let public_key = subject_public_key_info(certificate).ok()?;
        let credential = self.lookup_share(&credential_id(&public_key))?;
        let now = Timestamp::now().as_second();
        let scopes: Vec<ShareScope> = credential
            .share_scopes()
            .iter()
            .filter(|scope| scope.is_current_at(now))
            .cloned()
            .collect();
        if scopes.is_empty() {
            None
        } else {
            Some((CredentialId::new(credential.id.clone()), scopes))
        }
    }

    fn find_active(&self, id: &str) -> Option<&WorkloadCredential> {
        let now = Timestamp::now().as_second();
        self.credentials.iter().find(|credential| {
            bool::from(credential.id.as_bytes().ct_eq(id.as_bytes()))
                && credential.is_active_at(now)
        })
    }

    /// Number of records in this validated snapshot.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.credentials.len()
    }

    /// Whether this snapshot contains no records.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.credentials.is_empty()
    }
}

fn credential_from_record(record: &RegistryRecord) -> Result<WorkloadCredential, WorkloadError> {
    let public_key = decode_lower_hex(&record.public_key)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| {
            WorkloadError::Malformed("public_key is not non-empty lowercase hex".to_owned())
        })?;
    if record.id != credential_id(&public_key) {
        return Err(WorkloadError::Malformed(
            "a credential id does not match its public key".to_owned(),
        ));
    }
    if let Some(subject) = &record.subject {
        validate_subject(subject)?;
    }
    if let Some(org) = &record.managed {
        validate_org_name(org)?;
    }
    let kind = credential_kind(record)?;
    Ok(WorkloadCredential {
        id: record.id.clone(),
        public_key,
        kind,
        expires_at: record.expires_at,
        revoked_at: record.revoked_at,
        recorded_for: record.principal,
        subject: record.subject.clone(),
        managed: record.managed.clone(),
    })
}

/// One record is exactly one kind. A mixture, or a terminal ceiling that
/// spells a share grant, refuses the whole registry.
fn credential_kind(record: &RegistryRecord) -> Result<CredentialKind, WorkloadError> {
    match (&record.satellite, record.share.is_empty()) {
        (Some(name), true) => {
            validate_satellite_name(name)?;
            if !record.scopes.is_empty() {
                return Err(WorkloadError::Malformed(
                    "a satellite credential carries no scope ceiling".to_owned(),
                ));
            }
            Ok(CredentialKind::Satellite { name: name.clone() })
        }
        (Some(_), false) => Err(WorkloadError::Malformed(
            "a credential is a satellite or a share grant, never both".to_owned(),
        )),
        (None, false) => {
            if !record.scopes.is_empty() {
                return Err(WorkloadError::Malformed(
                    "a share credential carries no terminal scope ceiling".to_owned(),
                ));
            }
            Ok(CredentialKind::Share {
                scopes: share_scopes(&record.share, record.expires_at)?,
            })
        }
        (None, true) => {
            validate_scopes(&record.scopes)?;
            Ok(CredentialKind::Terminal {
                ceiling: record.scopes.clone(),
            })
        }
    }
}

#[cfg(test)]
mod frozen {
    #[test]
    fn workload_keys() {
        phux_frozen::json::<super::RegistryFile>("workload-keys").check();
    }
}

#[cfg(test)]
mod downgrade {
    use super::WorkloadRegistry;

    #[test]
    fn an_unknown_share_field_rejects_the_whole_registry() {
        // `RegistryRecord` is `deny_unknown_fields`. One field this build
        // does not know makes the whole file malformed, so no credential
        // from it is loaded. A share grant is a `share` array of grammar
        // strings; a bool in that place is not that field.
        let raw = br#"{"version":1,"credentials":[{"id":"abc","public_key":"aa","scopes":[],"expires_at":null,"revoked_at":null,"share":true}]}"#;
        assert!(WorkloadRegistry::from_bytes(raw).is_err());
    }
}

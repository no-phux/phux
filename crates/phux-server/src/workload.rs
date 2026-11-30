//! mTLS workload authority material and registry (ADR-0116).
//!
//! TLS proves key possession; this module decides which public keys are
//! admitted and with what scope ceiling. The CA is separate from the server
//! leaf, so leaves renew without changing workload identity. Files are
//! owner-only, no-follow, and replaced atomically under a lock
//! (`docs/remote.md#who-can-connect`); each write advances a generation a running
//! server observes ([`ReloadingWorkloadRegistry`]). Enrollment accepts only
//! public material ([`ClientMaterial`]), and no diagnostic names the CA key
//! path.

mod authority;
mod client;
mod enrollment;
mod material;
mod org_roots;
mod registry;
mod reload;
mod server_identity;
pub mod tickets;
mod validate;

pub use authority::*;
pub use enrollment::*;
pub use registry::*;
pub use validate::*;

pub use client::{
    ClientRequest, IssuedIdentity, remove_identity_files, remove_owned_file,
    stored_certificate_expiry, stored_certificate_validity, stored_chain_authority,
    stored_credential_id,
};

pub use material::{ClientMaterial, MAX_MATERIAL_BYTES, MaterialError};
pub use org_roots::{ClientRoots, org_roots_dir};
pub use phux_protocol::scope::ScopeGrammarError;
use phux_protocol::scope::TerminalScopeSet;
use phux_protocol::share::ShareScope;
pub use reload::{BrokenRegistry, RegistryObservation, ReloadingWorkloadRegistry};
pub use server_identity::{
    IssuedServerIdentity, Rotation, ServerPair, issue_server_identity, rotate_authority,
};

use std::io;
use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

// Names `tests` reaches through `use super::*`.
#[cfg(test)]
use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
#[cfg(test)]
use rustls::pki_types::pem::PemObject;
#[cfg(test)]
use rustls::pki_types::{CertificateDer, CertificateSigningRequestDer, UnixTime};
#[cfg(test)]
use std::path::Path;

const STORE_VERSION: u32 = 1;

/// Prefix of the canonical credential-id and fingerprint spelling.
const DIGEST_PREFIX: &str = "sha256:";

/// Latest expiry a credential may carry, as seconds from now (20 years).
/// Also keeps an issued certificate's validity inside X.509's date range.
pub const MAX_EXPIRY_SECONDS: i64 = 20 * 365 * 24 * 60 * 60;

/// Default lifetime of a share grant: one hour.
pub const DEFAULT_SHARE_TTL_SECONDS: i64 = 60 * 60;

/// Longest lifetime of a share grant: twelve hours. A share grant has no
/// non-expiring form.
pub const MAX_SHARE_TTL_SECONDS: i64 = 12 * 60 * 60;

/// Errors from provisioning, enrolling into, or loading workload authority
/// material. No variant carries key bytes or the CA private-key path.
#[derive(Debug, thiserror::Error)]
pub enum WorkloadError {
    /// Filesystem operation failed.
    #[error("workload authority io: {0}")]
    Io(#[from] io::Error),
    /// Certificate generation or signing failed.
    #[error("workload authority certificate: {0}")]
    Certificate(#[from] rcgen::Error),
    /// A persisted registry is malformed or violates its invariants.
    #[error("malformed workload registry: {0}")]
    Malformed(String),
    /// The persisted CA certificate or key is unusable.
    #[error("malformed workload authority: {0}")]
    MalformedAuthority(&'static str),
    /// One half of the persistent CA pair exists.
    #[error(
        "partial workload authority pair: the CA {present} exists but its {missing} does not; remove it deliberately to mint a new authority (every enrolled client must re-enroll)"
    )]
    PartialPair {
        /// The half that survived.
        present: &'static str,
        /// The half that is absent.
        missing: &'static str,
    },
    /// A file or directory failed its ownership, type, or mode check.
    #[error("workload {file} {reason}")]
    Insecure {
        /// The role of the file (never its path).
        file: &'static str,
        /// The rule it broke.
        reason: &'static str,
    },
    /// The file changed during every bounded read attempt.
    #[error("a workload authority file kept changing while it was read")]
    Unstable,
    /// A scope string breaks the registry grammar. `index` is 1-based.
    #[error("workload scope {index}: {reason}")]
    InvalidScope {
        /// Position of the scope among those supplied, counting from 1.
        index: usize,
        /// The rule it broke.
        reason: ScopeGrammarError,
    },
    /// A persisted scope names a session (`group:`) or Terminal
    /// (`terminal:`) id, which restarts with the server; the keyed
    /// `session:<key>` and `resource:<key>` name the same records durably.
    /// `index` is 1-based.
    #[error(
        "workload scope {index}: group: and terminal: selectors name ids that restart with the server, so a registry cannot hold them; name the record with session:<key> or resource:<key>"
    )]
    UnstableSelector {
        /// Position of the scope among those supplied, counting from 1.
        index: usize,
    },
    /// A credential was supplied with no scope at all.
    #[error("a workload credential needs at least one scope")]
    NoScopes,
    /// An expiry at or before now, or beyond [`MAX_EXPIRY_SECONDS`].
    #[error("a workload credential expiry must be later than now and at most 20 years away")]
    InvalidExpiry,
    /// A share grant expires in the past, or more than twelve hours away.
    #[error("a share grant must expire in the future and within 12 hours")]
    InvalidShareExpiry,
    /// A share grant string is not `read@share:NAME` or `rw@share:NAME[/prefix]`.
    #[error(
        "a share grant is read@share:NAME or rw@share:NAME[/prefix]: the name is 1 to 64 of a-z, 0-9, and '-', and the prefix stays inside that folder"
    )]
    InvalidShareGrant,
    /// A credential id that is not in the canonical spelling.
    #[error("a workload credential id is `sha256:` followed by 64 lowercase hexadecimal digits")]
    InvalidCredentialId,
    /// The public key is already enrolled (revoked or not).
    #[error("workload credential {0} is already enrolled; enroll a new key instead")]
    AlreadyRegistered(String),
    /// No enrolled credential has this id.
    #[error("no workload credential {0} is enrolled")]
    NotFound(String),
    /// Enrollment needs a CA that has not been initialized.
    #[error("no workload authority exists yet; run `phux workload authority --init`")]
    AuthorityMissing,
    /// A supplied certificate does not verify against this authority.
    #[error("the certificate does not chain to this workload authority or is not currently valid")]
    NotIssuedByAuthority,
    /// A `sync-managed` document is malformed or names another organization.
    #[error("malformed managed credentials document: {0}")]
    ManagedDocument(String),
    /// A managed certificate does not verify against its organization's
    /// roots. `index` is 1-based.
    #[error(
        "managed credential {index}: the certificate does not chain to the organization's roots or is not currently valid"
    )]
    NotIssuedByOrg {
        /// Position of the credential in the document, counting from 1.
        index: usize,
    },
    /// The supplied enrollment material was refused.
    #[error(transparent)]
    Material(#[from] MaterialError),
    /// A development build aimed at the production workload authority
    /// ([`phux_config::production::refuse_dev_on_production_state`]).
    #[error("{0}")]
    ProductionState(String),
    /// An authority's reply to a client CSR was refused
    /// ([`ClientRequest::accept`]); the reply is never echoed.
    #[error("the issued client certificate was refused: {0}")]
    IssuedMismatch(&'static str),
    /// A client identity file already exists where a new one would go.
    #[error("a client identity file already exists; a new identity is never written over one")]
    AlreadyStored,
}

/// Where workload authority material lives. `PHUX_WORKLOAD_CA`,
/// `PHUX_WORKLOAD_CA_KEY`, and `PHUX_WORKLOAD_KEYS` select non-default
/// locations; they name files and never carry their contents.
#[derive(Clone)]
pub struct WorkloadPaths {
    /// CA certificate (public).
    pub ca_cert: PathBuf,
    /// CA private key (secret; never printed).
    pub ca_key: PathBuf,
    /// Workload-key registry.
    pub registry: PathBuf,
}

impl std::fmt::Debug for WorkloadPaths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkloadPaths")
            .field("ca_cert", &self.ca_cert)
            .field("ca_key", &"[withheld]")
            .field("registry", &self.registry)
            .finish()
    }
}

/// Overrides the workload CA certificate location.
pub const WORKLOAD_CA_ENV: &str = "PHUX_WORKLOAD_CA";
/// Overrides the workload CA private key location.
pub const WORKLOAD_CA_KEY_ENV: &str = "PHUX_WORKLOAD_CA_KEY";
/// Overrides the issued workload key ledger location.
pub const WORKLOAD_KEYS_ENV: &str = "PHUX_WORKLOAD_KEYS";

impl WorkloadPaths {
    /// The configured locations: each environment override, else the
    /// default under the state directory. For the CLI verbs; the server
    /// runtime resolves them through its [`crate::runtime::ServerEnv`].
    #[must_use]
    pub fn from_env() -> Self {
        let path = |var: &str| std::env::var_os(var).map(PathBuf::from);
        Self::with_overrides(
            path(WORKLOAD_CA_ENV),
            path(WORKLOAD_CA_KEY_ENV),
            path(WORKLOAD_KEYS_ENV),
        )
    }

    /// The given locations, each defaulting under the state directory.
    #[must_use]
    pub fn with_overrides(
        ca_cert: Option<PathBuf>,
        ca_key: Option<PathBuf>,
        registry: Option<PathBuf>,
    ) -> Self {
        Self {
            ca_cert: ca_cert.unwrap_or_else(default_ca_cert_path),
            ca_key: ca_key.unwrap_or_else(default_ca_key_path),
            registry: registry.unwrap_or_else(default_registry_path),
        }
    }

    /// Enroll `key` through a CSR with `*@global`, writing the issued chain
    /// (leaf, then CA) to `chain_out`.
    #[cfg(test)]
    pub(crate) fn enroll_test_key(
        &self,
        key: &rcgen::KeyPair,
        chain_out: &Path,
    ) -> RegisteredCredential {
        let csr = rcgen::CertificateParams::new(vec!["client".to_owned()])
            .unwrap()
            .serialize_request(key)
            .unwrap();
        let material = ClientMaterial::from_pem(csr.pem().unwrap().as_bytes()).unwrap();
        let expires = jiff::Timestamp::now().as_second() + 3600;
        let prepared = prepare_enrollment(self, &material, expires).unwrap();
        std::fs::write(chain_out, prepared.issued_chain_pem().unwrap()).unwrap();
        prepared
            .commit(&self.registry, vec!["*@global".to_owned()], expires)
            .unwrap()
    }

    /// The default file names under `dir`.
    #[cfg(test)]
    pub(crate) fn in_dir(dir: &Path) -> Self {
        Self {
            ca_cert: dir.join("workload-ca.pem"),
            ca_key: dir.join("workload-ca.key"),
            registry: dir.join("workload-keys"),
        }
    }
}

/// The ceiling a paired device enrolls with: every verb on the whole host.
///
/// `phux host add` enrolls it over ssh and a `phux pair --enroll` ticket
/// carries it. Enrollment grants no authority ssh did not already grant. Spelled out
/// rather than `*`, which a far host's shell would glob.
pub const PAIRED_DEVICE_SCOPE: &str =
    "inventory,observe,create,bind,input,signal,organize,terminate@global";

/// The watch grants a person's device paired with full control also holds.
///
/// They reach every window and display on the host (`docs/authority.md`).
/// Watching them is never inherited from [`PAIRED_DEVICE_SCOPE`], so pairing
/// a human principal adds these; an automation key never gets them.
pub const PAIRED_DEVICE_WATCH_SCOPES: [&str; 2] = ["observe@display", "observe@window"];

/// The original pairing ceiling, retained only for legacy principal
/// inference and an explicit owner-requested repair. Loading it never adds verbs.
pub(crate) const LEGACY_PAIRED_DEVICE_SCOPE: &str =
    "inventory,observe,create,bind,input,signal@global";

/// Who a registry credential was enrolled for (ADR-0163 §6,
/// `docs/remote.md#who-can-connect`): a person's paired device, or an automation.
/// It decides input-lease precedence, never scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnrolledFor {
    /// A device a person paired (phone, desktop): a human principal.
    Human,
    /// An unattended workload: a non-human principal.
    Automation,
}

impl EnrolledFor {
    /// The spelling the registry and `phux workload` use.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Automation => "automation",
        }
    }

    /// Who a credential recorded without the field was enrolled for, by its
    /// enrollment origin. Before pairing recorded the principal explicitly,
    /// it used exactly the legacy six-verb pairing ceiling. Do not compare
    /// against today's full ceiling: that would reclassify old wildcard
    /// automation as human when the verb vocabulary grows.
    #[must_use]
    pub fn by_ceiling(scopes: &[String]) -> Self {
        let paired = parse_ceiling(&[LEGACY_PAIRED_DEVICE_SCOPE.to_owned()]).ok();
        if paired.is_some() && parse_ceiling(scopes).ok() == paired {
            Self::Human
        } else {
            Self::Automation
        }
    }

    /// The principal kind a connection admitted under it acts as.
    #[must_use]
    pub const fn kind(self) -> phux_core::actor::PrincipalKind {
        match self {
            Self::Human => phux_core::actor::PrincipalKind::Human,
            Self::Automation => phux_core::actor::PrincipalKind::Automation,
        }
    }
}

impl std::str::FromStr for EnrolledFor {
    type Err = WorkloadError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "human" => Ok(Self::Human),
            "automation" => Ok(Self::Automation),
            _ => Err(WorkloadError::Malformed(format!(
                "principal must be human or automation, not {value:?}"
            ))),
        }
    }
}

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
    /// Admitted only on the satellite and coordination ALPNs.
    Satellite {
        /// The satellite name.
        name: String,
    },
    /// A folder-scoped share grant. Every scope names the same share folder.
    /// Admitted on no terminal, satellite, or coordination path.
    Share {
        /// The grants, each already checked against the share grammar.
        scopes: Vec<ShareScope>,
    },
}

/// A workload credential id (`sha256:` and 64 lowercase hexadecimal digits).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CredentialId(String);

impl CredentialId {
    pub(crate) const fn new(id: String) -> Self {
        Self(id)
    }

    /// The id as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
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
    /// Absolute Unix expiry, if any. A share credential always has one.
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
    /// As [`validate_scopes`]. A record in a loaded snapshot always parses,
    /// because loading validated it.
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

/// A test organization: its root, the leaves it issues, and the documents
/// `sync-managed` reads.
#[cfg(test)]
pub(crate) struct TestOrg {
    /// The organization's name, as documents and records carry it.
    pub(crate) name: &'static str,
    ca: rcgen::CertifiedIssuer<'static, rcgen::KeyPair>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test support")]
impl TestOrg {
    /// A fresh organization with its own root.
    pub(crate) fn new(name: &'static str) -> Self {
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, format!("{name} root"));
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params.key_usages = vec![
            rcgen::KeyUsagePurpose::KeyCertSign,
            rcgen::KeyUsagePurpose::DigitalSignature,
        ];
        let key = rcgen::KeyPair::generate().unwrap();
        Self {
            name,
            ca: rcgen::CertifiedIssuer::self_signed(params, key).unwrap(),
        }
    }

    /// A client leaf for `key`, issued by this organization, as PEM.
    pub(crate) fn leaf(&self, key: &rcgen::KeyPair) -> String {
        let mut params = rcgen::CertificateParams::new(vec!["device".to_owned()]).unwrap();
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        self.sign(&params, key)
    }

    /// `params` for `key`, signed by this organization's root, as PEM.
    pub(crate) fn sign(&self, params: &rcgen::CertificateParams, key: &rcgen::KeyPair) -> String {
        params.signed_by(key, &*self.ca).unwrap().pem()
    }

    /// The document listing `credentials` under this organization's root.
    pub(crate) fn document(&self, credentials: &[serde_json::Value]) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "v": 1,
            "org": self.name,
            "roots": [self.ca.pem()],
            "credentials": credentials,
        }))
        .unwrap()
    }
}

/// One document entry: `leaf` with `scopes`, for a person, for an hour.
#[cfg(test)]
pub(crate) fn managed_entry(leaf: &str, scopes: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "certificate": leaf,
        "scopes": scopes,
        "principal": "human",
        "subject": "dev@example.com",
        "expires_at": (Timestamp::now() + jiff::SignedDuration::from_hours(1)).to_string(),
    })
}

#[cfg(test)]
#[path = "workload/tests.rs"]
mod tests;

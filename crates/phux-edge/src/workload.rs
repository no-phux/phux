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
mod kind;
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
    stored_credential_id, stored_leaf_pem,
};
pub use kind::{CredentialKind, WorkloadCredential};

pub use material::{ClientMaterial, MAX_MATERIAL_BYTES, MaterialError};
pub(crate) use org_roots::ClientRoots;
use org_roots::has_org_roots;
#[cfg(test)]
use org_roots::org_roots_dir;
pub(crate) use phux_protocol::scope::ScopeGrammarError;
pub(crate) use reload::BrokenRegistry;
pub use reload::{RegistryObservation, ReloadingWorkloadRegistry};
pub use server_identity::{Rotation, ServerPair, issue_server_identity, rotate_authority};

use std::io;
use std::path::PathBuf;

#[cfg(test)]
use jiff::Timestamp;
use phux_protocol::scope::{EffectiveClause, EffectiveScopeSet};
use serde::{Deserialize, Serialize};

// Names `tests` reaches through `use super::*`.
#[cfg(test)]
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
#[cfg(test)]
use rustls::pki_types::pem::PemObject;
#[cfg(test)]
use rustls::pki_types::{CertificateDer, CertificateSigningRequestDer, UnixTime};
#[cfg(any(test, feature = "testing"))]
use std::path::Path;

const STORE_VERSION: u32 = 1;

/// Prefix of the canonical credential-id and fingerprint spelling.
const DIGEST_PREFIX: &str = "sha256:";

/// Latest expiry a credential may carry, as seconds from now (20 years).
/// Also keeps an issued certificate's validity inside X.509's date range.
pub(crate) const MAX_EXPIRY_SECONDS: i64 = 20 * 365 * 24 * 60 * 60;

/// Longest lifetime of a share grant: twelve hours. A share grant has no
/// non-expiring form.
pub const MAX_SHARE_TTL_SECONDS: i64 = 12 * 60 * 60;

/// Extra seconds a loaded share grant may sit past [`MAX_SHARE_TTL_SECONDS`]
/// so two clocks that disagree by a minute do not refuse a grant that was
/// minted at the cap.
pub(crate) const SHARE_EXPIRY_SLACK_SECONDS: i64 = 60;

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
        "workload scope {index}: group: and terminal: selectors name numbers, which are not lasting names, so a registry cannot hold them; name the record with session:<key> or resource:<key>"
    )]
    UnstableSelector {
        /// Position of the scope among those supplied, counting from 1.
        index: usize,
    },
    /// A credential was supplied with no scope at all.
    #[error("a workload credential needs at least one scope")]
    NoScopes,
    /// An expiry at or before now, or beyond `MAX_EXPIRY_SECONDS`.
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
    /// Somebody can't be invited to a block like this
    /// ([`tickets::invite`]).
    #[error("{0}")]
    Guest(String),
    /// A credential id that is not in the canonical spelling.
    #[error("a workload credential id is `sha256:` followed by 64 lowercase hexadecimal digits")]
    InvalidCredentialId,
    /// The public key is already enrolled (revoked or not).
    #[error("workload credential {0} is already enrolled; enroll a new key instead")]
    AlreadyRegistered(String),
    /// No enrolled credential has this id.
    #[error("no workload credential {0} is enrolled")]
    NotFound(String),
    /// Nothing can take this credential's place.
    #[error("that workload credential {0}")]
    CannotRenew(&'static str),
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
pub(crate) const WORKLOAD_CA_ENV: &str = "PHUX_WORKLOAD_CA";
/// Overrides the workload CA private key location.
pub(crate) const WORKLOAD_CA_KEY_ENV: &str = "PHUX_WORKLOAD_CA_KEY";
/// Overrides the issued workload key ledger location.
pub(crate) const WORKLOAD_KEYS_ENV: &str = "PHUX_WORKLOAD_KEYS";

/// Whether a variable names where some of that is. An empty one names nothing.
fn is_authority_named(lookup: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    [WORKLOAD_CA_ENV, WORKLOAD_CA_KEY_ENV, WORKLOAD_KEYS_ENV]
        .into_iter()
        .filter_map(lookup)
        .any(|path| !path.is_empty())
}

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
        self.enroll_test_scopes(key, chain_out, &["*@global"], None)
    }

    /// Enroll `key` with those scopes, and put its chain at `chain_out` (tests only).
    ///
    /// # Panics
    ///
    /// When that fails.
    #[cfg(any(test, feature = "testing"))]
    #[allow(clippy::unwrap_used, reason = "tests only")]
    pub fn enroll_test_scopes(
        &self,
        key: &rcgen::KeyPair,
        chain_out: &Path,
        scopes: &[&str],
        enrolled_for: Option<EnrolledFor>,
    ) -> RegisteredCredential {
        let scopes = scopes.iter().map(ToString::to_string).collect();
        let csr = rcgen::CertificateParams::new(vec!["client".to_owned()])
            .unwrap()
            .serialize_request(key)
            .unwrap();
        let material = ClientMaterial::from_pem(csr.pem().unwrap().as_bytes()).unwrap();
        let expires = jiff::Timestamp::now().as_second() + 3600;
        let prepared = prepare_enrollment(self, &material, expires).unwrap();
        std::fs::write(chain_out, prepared.issued_chain_pem().unwrap()).unwrap();
        prepared
            .commit_replacing(&self.registry, scopes, expires, None, enrolled_for)
            .unwrap()
    }

    /// The default file names under `dir`.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn in_dir(dir: &Path) -> Self {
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
pub const LEGACY_PAIRED_DEVICE_SCOPE: &str = "inventory,observe,create,bind,input,signal@global";

/// Whether these are the rights of a device that was paired with
/// [`LEGACY_PAIRED_DEVICE_SCOPE`] and not repaired since. It may have been
/// given the watch grants later.
#[must_use]
pub fn is_legacy_pairing(clauses: &[EffectiveClause]) -> bool {
    let gives = |scope: &str| {
        let scope = parse_ceiling(&[scope.to_owned()]).ok()?;
        EffectiveScopeSet::unattenuated(&scope).ok()
    };
    let is_of = |scope: &str, clause: &EffectiveClause| {
        gives(scope).is_some_and(|gives| gives.clauses().contains(clause))
    };
    let mut others = clauses
        .iter()
        .filter(|clause| !is_of(LEGACY_PAIRED_DEVICE_SCOPE, clause));
    let watches = |clause| {
        PAIRED_DEVICE_WATCH_SCOPES
            .iter()
            .any(|to| is_of(to, clause))
    };
    others.clone().count() < clauses.len() && others.all(watches)
}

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
                "principal must be human or automation, not {}",
                phux_protocol::text::quoted(value)
            ))),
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

//! External activation witness port and an in-process adapter for tests.
//!
//! The witness is the non-clonable authority outside the coordinator store.
//! It holds only `(CoordinatorId, last_authority_epoch, activation_sequence,
//! active_lease)` and never work state. A production witness signs
//! certificates with a pinned Ed25519 key it does not expose to the store;
//! [`AuthorityWitness`] is the port in front of it. [`LocalWitness`] is an
//! in-process adapter for one host: it enforces the same one-lease-per-
//! coordinator and strictly-advancing-epoch rules, without signing.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::error::{ActivationRefusal, Error};
use crate::id::{ActivationSequence, AuthorityEpoch, CoordinatorId, IncarnationId};

/// Longest activation certificate lifetime the protocol allows, in seconds.
pub const MAX_CERTIFICATE_SECS: u64 = 60;

/// Wall clock the coordinator reads for expiry and row timestamps.
pub trait Clock: fmt::Debug + Send + Sync {
    /// Seconds since the Unix epoch.
    fn now_secs(&self) -> u64;
}

/// The system wall clock.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }
}

/// A clock moved by hand, for expiry tests.
#[derive(Debug, Default)]
pub struct ManualClock {
    now: AtomicU64,
}

impl ManualClock {
    /// Start at `now` seconds.
    #[must_use]
    pub const fn new(now: u64) -> Self {
        Self {
            now: AtomicU64::new(now),
        }
    }

    /// Set the current time.
    pub fn set(&self, now: u64) {
        self.now.store(now, Ordering::SeqCst);
    }

    /// Move forward by `secs`.
    pub fn advance(&self, secs: u64) {
        let _ = self.now.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_secs(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

/// What an activation asks the witness to certify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationRequest {
    /// Coordinator lineage the certificate is for.
    pub coordinator_id: CoordinatorId,
    /// Epoch the caller proposes; must exceed both store and witness.
    pub authority_epoch: AuthorityEpoch,
    /// Fresh incarnation of the requesting process start.
    pub incarnation_id: IncarnationId,
}

/// Witness certificate over one activation.
///
/// Mirrors the certificate fields of spec §12; the wire handshake carries
/// the signed bytes and pins the witness key outside the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationCertificate {
    /// Certificate format version; `1` in this slice.
    pub version: u8,
    /// Witness identity.
    pub witness_id: [u8; 16],
    /// Coordinator lineage certified.
    pub coordinator_id: CoordinatorId,
    /// Activation ordinal the witness granted.
    pub activation_sequence: ActivationSequence,
    /// Authority epoch granted.
    pub authority_epoch: AuthorityEpoch,
    /// Incarnation certified for this lease.
    pub incarnation_id: IncarnationId,
    /// Secret fencing token. Only its `SHA-256` enters the store.
    pub fencing_token: [u8; 32],
    /// Issue time, seconds since the Unix epoch.
    pub issued_at: u64,
    /// Expiry time, seconds since the Unix epoch.
    pub expires_at: u64,
}

impl ActivationCertificate {
    /// `SHA-256` of the fencing token; this is what the store and guard hold.
    #[must_use]
    pub fn fencing_token_sha256(&self) -> [u8; 32] {
        sha256(&self.fencing_token)
    }

    /// Whether the lease has run out at `now_secs`.
    #[must_use]
    pub const fn is_expired(&self, now_secs: u64) -> bool {
        now_secs >= self.expires_at
    }

    /// Whether this certificate was issued over exactly `request`.
    #[must_use]
    pub fn certifies(&self, request: &ActivationRequest) -> bool {
        self.version == 1
            && self.coordinator_id == request.coordinator_id
            && self.authority_epoch == request.authority_epoch
            && self.incarnation_id == request.incarnation_id
    }
}

/// The external activation witness.
///
/// Production witnesses hold durable monotonic state that cannot roll back
/// and sign certificates with a key pinned outside the store.
pub trait AuthorityWitness: fmt::Debug {
    /// Highest authority epoch this witness granted `coordinator_id`.
    ///
    /// # Errors
    ///
    /// Any witness transport or storage failure.
    fn last_epoch(&self, coordinator_id: CoordinatorId) -> Result<Option<AuthorityEpoch>, Error>;

    /// Grant one activation lease.
    ///
    /// Refuses with [`ActivationRefusal::LeaseActive`] while a prior lease for
    /// the same coordinator is unexpired, and with
    /// [`ActivationRefusal::EpochNotAdvancing`] unless the proposed epoch is
    /// strictly greater than the witness's last granted epoch.
    ///
    /// # Errors
    ///
    /// [`Error::ActivationRefused`] or a witness failure.
    fn activate(
        &self,
        request: &ActivationRequest,
        now_secs: u64,
    ) -> Result<ActivationCertificate, Error>;

    /// Spend the fencing token of a live lease so a new activation may be
    /// granted. Only the exact current certificate may relinquish.
    ///
    /// # Errors
    ///
    /// [`ActivationRefusal::CertificateMismatch`] when the certificate is not
    /// the live lease for its coordinator.
    fn relinquish(&self, certificate: &ActivationCertificate) -> Result<(), Error>;
}

#[derive(Debug)]
struct Lease {
    certificate: ActivationCertificate,
}

#[derive(Debug, Default)]
struct WitnessState {
    last_epoch: u64,
    activation_sequence: u64,
    lease: Option<Lease>,
}

/// In-process witness adapter for tests and single-host use.
///
/// Not a substitute for an external, non-clonable witness across hosts: two
/// processes each holding a `LocalWitness` would each grant activations.
#[derive(Debug)]
pub struct LocalWitness {
    witness_id: [u8; 16],
    state: Mutex<HashMap<[u8; 16], WitnessState>>,
}

impl LocalWitness {
    /// Create a witness with a fresh witness id.
    ///
    /// # Errors
    ///
    /// [`Error::Random`] when the system generator fails.
    pub fn new() -> Result<Self, Error> {
        let mut witness_id = [0_u8; 16];
        loop {
            getrandom::fill(&mut witness_id).map_err(|err| Error::Random(err.to_string()))?;
            if witness_id.iter().any(|byte| *byte != 0) {
                break;
            }
        }
        Ok(Self {
            witness_id,
            state: Mutex::new(HashMap::new()),
        })
    }

    /// The witness identity certificates carry.
    #[must_use]
    pub const fn witness_id(&self) -> &[u8; 16] {
        &self.witness_id
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 16], WitnessState>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl AuthorityWitness for LocalWitness {
    fn last_epoch(&self, coordinator_id: CoordinatorId) -> Result<Option<AuthorityEpoch>, Error> {
        let state = self.lock();
        match state
            .get(coordinator_id.as_bytes())
            .map(|entry| entry.last_epoch)
        {
            None | Some(0) => Ok(None),
            Some(epoch) => Ok(Some(AuthorityEpoch::new(epoch)?)),
        }
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "the witness mutex stays held across token minting so one activation is atomic"
    )]
    fn activate(
        &self,
        request: &ActivationRequest,
        now_secs: u64,
    ) -> Result<ActivationCertificate, Error> {
        let mut state = self.lock();
        let entry = state.entry(*request.coordinator_id.as_bytes()).or_default();
        if let Some(lease) = &entry.lease {
            if !lease.certificate.is_expired(now_secs) {
                return Err(Error::ActivationRefused(ActivationRefusal::LeaseActive));
            }
            entry.lease = None;
        }
        let proposed = request.authority_epoch.get();
        if proposed <= entry.last_epoch {
            return Err(Error::ActivationRefused(
                ActivationRefusal::EpochNotAdvancing,
            ));
        }
        let sequence = entry
            .activation_sequence
            .checked_add(1)
            .ok_or(Error::CounterOverflow {
                counter: "ActivationSequence",
            })?;
        let activation_sequence = ActivationSequence::new(sequence)?;
        let mut fencing_token = [0_u8; 32];
        loop {
            getrandom::fill(&mut fencing_token).map_err(|err| Error::Random(err.to_string()))?;
            if fencing_token.iter().any(|byte| *byte != 0) {
                break;
            }
        }
        let certificate = ActivationCertificate {
            version: 1,
            witness_id: self.witness_id,
            coordinator_id: request.coordinator_id,
            activation_sequence,
            authority_epoch: request.authority_epoch,
            incarnation_id: request.incarnation_id,
            fencing_token,
            issued_at: now_secs,
            expires_at: now_secs.saturating_add(MAX_CERTIFICATE_SECS),
        };
        entry.last_epoch = proposed;
        entry.activation_sequence = sequence;
        entry.lease = Some(Lease {
            certificate: certificate.clone(),
        });
        Ok(certificate)
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "the witness mutex stays held across validation and save so one relinquishment is atomic"
    )]
    fn relinquish(&self, certificate: &ActivationCertificate) -> Result<(), Error> {
        let mut state = self.lock();
        let Some(entry) = state.get_mut(certificate.coordinator_id.as_bytes()) else {
            return Err(Error::ActivationRefused(
                ActivationRefusal::CertificateMismatch,
            ));
        };
        let Some(lease) = &entry.lease else {
            return Err(Error::ActivationRefused(
                ActivationRefusal::CertificateMismatch,
            ));
        };
        let live = &lease.certificate;
        if live.authority_epoch != certificate.authority_epoch
            || live.activation_sequence != certificate.activation_sequence
            || live.fencing_token != certificate.fencing_token
        {
            return Err(Error::ActivationRefused(
                ActivationRefusal::CertificateMismatch,
            ));
        }
        entry.lease = None;
        Ok(())
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0_u8; 32];
    for (slot, byte) in out.iter_mut().zip(digest.iter()) {
        *slot = *byte;
    }
    out
}

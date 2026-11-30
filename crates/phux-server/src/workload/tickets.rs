//! Single-use enrollment tickets (`docs/remote.md#pairing-with-a-link`, ADR-0154).
//!
//! `phux pair --enroll` mints one: a 256-bit secret the connect link carries,
//! of which this store keeps only the SHA-256, beside the scope ceiling and
//! lifetime the credential it enrolls will get and the ticket's own expiry.
//! The first redemption consumes it, under the store lock, before anything
//! is issued, so two devices racing one ticket enroll at most one key. The
//! file sits beside the registry and obeys its rules (owner-only, no-follow,
//! locked atomic replacement).
//!
//! A satellite ticket (`phux host ticket`, ADR-0182) names the satellite the
//! credential it enrolls will be; the ticket, never the requester, decides
//! that role. An unspent ticket can be revoked (`phux workload revoke t-…`).

use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use super::{WorkloadError, validate_scopes};
use crate::secure_file::{self, FileRole};

/// File name beside the workload registry.
pub const TICKETS_FILE: &str = "enrollment-tickets";

/// Bytes of ticket secret.
pub const TICKET_BYTES: usize = 32;

/// Default ticket lifetime: long enough to scan a QR code.
pub const DEFAULT_TICKET_SECONDS: i64 = 10 * 60;

/// Default lifetime of the credential a ticket enrolls: a device without ssh
/// cannot renew unattended, so a year rather than `add-key`'s 90 days.
pub const DEFAULT_CREDENTIAL_SECONDS: i64 = 365 * 24 * 60 * 60;

/// Consumed or expired tickets are kept this long (for diagnosis), then
/// pruned at the next mint.
const KEEP_SPENT_SECONDS: i64 = 24 * 60 * 60;

const STORE_VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketFile {
    version: u32,
    tickets: Vec<TicketRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketRecord {
    /// Non-secret handle, logged at mint and redemption.
    id: String,
    /// Lowercase hex SHA-256 of the secret.
    secret_sha256: String,
    scopes: Vec<String>,
    credential_seconds: i64,
    expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    used_at: Option<i64>,
    /// When it was revoked unspent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revoked_at: Option<i64>,
    /// The satellite name a satellite ticket enrolls (ADR-0182); `None` for
    /// a device ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    satellite: Option<String>,
    /// Share-grant grammar a share ticket enrolls. Empty for a device or
    /// satellite ticket, so a store that predates share grants still loads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    share: Vec<String>,
}

/// A freshly minted ticket. The secret is shown once and never stored.
pub struct MintedTicket {
    /// Non-secret handle.
    pub id: String,
    /// The secret, lowercase hex: what the link carries.
    pub secret_hex: String,
    /// When it stops being redeemable (Unix seconds).
    pub expires_at: i64,
}

impl std::fmt::Debug for MintedTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MintedTicket")
            .field("id", &self.id)
            .field("secret_hex", &"[withheld]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// What a redeemed ticket authorizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redeemed {
    /// The ticket's handle.
    pub id: String,
    /// The scope ceiling to enroll with.
    pub scopes: Vec<String>,
    /// The credential's absolute expiry (Unix seconds).
    pub credential_expires_at: i64,
    /// The satellite it enrolls, for a satellite ticket.
    pub satellite: Option<String>,
    /// The share grants it enrolls, for a share ticket.
    pub share: Vec<String>,
}

/// The tickets store beside the registry at `registry`.
#[must_use]
pub fn tickets_path(registry: &Path) -> PathBuf {
    registry.with_file_name(TICKETS_FILE)
}

/// Mint a ticket into the store at `path`.
///
/// # Errors
///
/// An invalid scope, a non-positive lifetime, or a store failure.
pub fn mint_ticket(
    path: &Path,
    scopes: Vec<String>,
    credential_seconds: i64,
    ticket_seconds: i64,
) -> Result<MintedTicket, WorkloadError> {
    validate_scopes(&scopes)?;
    mint(
        path,
        scopes,
        None,
        Vec::new(),
        credential_seconds,
        ticket_seconds,
        false,
    )
}

/// Mint a ticket that enrolls satellite `name` (ADR-0182) into the store at
/// `path`. The credential it enrolls carries no scope ceiling.
///
/// # Errors
///
/// An invalid name, a non-positive lifetime, or a store failure.
pub fn mint_satellite_ticket(
    path: &Path,
    name: &str,
    credential_seconds: i64,
    ticket_seconds: i64,
) -> Result<MintedTicket, WorkloadError> {
    super::validate_satellite_name(name)?;
    mint(
        path,
        Vec::new(),
        Some(name.to_owned()),
        Vec::new(),
        credential_seconds,
        ticket_seconds,
        false,
    )
}

/// Mint a ticket that enrolls the share grants `grants`.
///
/// The credential expires `credential_seconds` after redemption, at most
/// twelve hours, and is a share credential rather than a terminal or
/// satellite one.
///
/// # Errors
///
/// An invalid grant, a lifetime outside 1 second..=12 hours, or a store failure.
pub fn mint_share_ticket(
    path: &Path,
    grants: Vec<String>,
    credential_seconds: i64,
    ticket_seconds: i64,
) -> Result<MintedTicket, WorkloadError> {
    if !(1..=super::MAX_SHARE_TTL_SECONDS).contains(&credential_seconds) {
        return Err(WorkloadError::InvalidShareExpiry);
    }
    // The grammar is checked against an expiry inside the window. Redemption
    // mints the real expiry; this only refuses a grant the registry would.
    let expires_at = Timestamp::now()
        .as_second()
        .saturating_add(credential_seconds);
    super::validate::share_scopes(&grants, Some(expires_at))?;
    mint(
        path,
        Vec::new(),
        None,
        grants,
        credential_seconds,
        ticket_seconds,
        false,
    )
}

/// Mint a ticket that enrolls `grants` on a named share-only machine.
///
/// The credential does not expire. It lasts until it is revoked. The grants
/// are still a share credential, never a satellite or a terminal one.
///
/// # Errors
///
/// An invalid grant, a non-positive ticket lifetime, or a store failure.
pub fn mint_durable_share_ticket(
    path: &Path,
    grants: Vec<String>,
    ticket_seconds: i64,
) -> Result<MintedTicket, WorkloadError> {
    super::validate::share_scopes(&grants, None)?;
    mint(path, Vec::new(), None, grants, 0, ticket_seconds, true)
}

fn mint(
    path: &Path,
    scopes: Vec<String>,
    satellite: Option<String>,
    share: Vec<String>,
    credential_seconds: i64,
    ticket_seconds: i64,
    durable: bool,
) -> Result<MintedTicket, WorkloadError> {
    let durable = durable && !share.is_empty();
    if ticket_seconds <= 0
        || (!durable && (credential_seconds <= 0 || credential_seconds > super::MAX_EXPIRY_SECONDS))
    {
        return Err(WorkloadError::InvalidExpiry);
    }
    let credential_seconds = if durable { 0 } else { credential_seconds };
    let mut secret = [0_u8; TICKET_BYTES];
    getrandom::fill(&mut secret).map_err(|error| std::io::Error::other(error.to_string()))?;
    let mut handle = [0_u8; 4];
    getrandom::fill(&mut handle).map_err(|error| std::io::Error::other(error.to_string()))?;
    let now = Timestamp::now().as_second();
    let record = TicketRecord {
        id: format!("t-{}", hex::encode(handle)),
        secret_sha256: hex::encode(Sha256::digest(secret)),
        scopes,
        credential_seconds,
        expires_at: now.saturating_add(ticket_seconds),
        used_at: None,
        revoked_at: None,
        satellite,
        share,
    };
    let minted = MintedTicket {
        id: record.id.clone(),
        secret_hex: hex::encode(secret),
        expires_at: record.expires_at,
    };
    super::scrub(&mut secret);
    secure_file::with_lock(path, |held| {
        let mut file = load(path)?;
        file.tickets.retain(|ticket| {
            let spent = ticket
                .used_at
                .or(ticket.revoked_at)
                .unwrap_or(ticket.expires_at);
            spent.saturating_add(KEEP_SPENT_SECONDS) > now
        });
        file.tickets.push(record);
        commit(path, &file, held)
    })?;
    Ok(minted)
}

/// Consume the ticket whose secret is `secret` (raw bytes), if one is live.
///
/// Every record is compared in constant time, and a redemption that matches
/// nothing, an expired ticket, and a consumed one all return
/// [`WorkloadError::NotFound`] with no detail.
///
/// # Errors
///
/// [`WorkloadError::NotFound`] when no live ticket matches, or a store
/// failure.
pub fn redeem_ticket(path: &Path, secret: &[u8]) -> Result<Redeemed, WorkloadError> {
    let digest = hex::encode(Sha256::digest(secret));
    let now = Timestamp::now().as_second();
    secure_file::with_lock(path, |held| {
        let mut file = load(path)?;
        let mut found = None;
        for (index, ticket) in file.tickets.iter().enumerate() {
            let matches: bool = ticket
                .secret_sha256
                .as_bytes()
                .ct_eq(digest.as_bytes())
                .into();
            if matches {
                found = Some(index);
            }
        }
        let refused = || WorkloadError::NotFound("enrollment ticket".to_owned());
        let index = found.ok_or_else(refused)?;
        let ticket = &mut file.tickets[index];
        if ticket.used_at.is_some() || ticket.revoked_at.is_some() || ticket.expires_at <= now {
            return Err(refused());
        }
        ticket.used_at = Some(now);
        let durable = ticket.credential_seconds == 0 && !ticket.share.is_empty();
        let redeemed = Redeemed {
            id: ticket.id.clone(),
            scopes: ticket.scopes.clone(),
            credential_expires_at: if durable {
                0
            } else {
                now.saturating_add(ticket.credential_seconds)
            },
            satellite: ticket.satellite.clone(),
            share: ticket.share.clone(),
        };
        commit(path, &file, held)?;
        Ok(redeemed)
    })
}

/// Whether `id` spells a ticket handle (`t-` and eight lowercase hex digits),
/// as `phux workload revoke` tells one from a credential id.
#[must_use]
pub fn is_ticket_id(id: &str) -> bool {
    id.strip_prefix("t-").is_some_and(|hex| {
        hex.len() == 8 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Revoke the unspent ticket with handle `id`: it is refused from now on,
/// like a consumed one. `Ok(false)` when it was already spent, expired, or
/// revoked (nothing is written).
///
/// # Errors
///
/// [`WorkloadError::NotFound`] for an unknown handle, or a store failure.
pub fn revoke_ticket(path: &Path, id: &str) -> Result<bool, WorkloadError> {
    let now = Timestamp::now().as_second();
    secure_file::with_lock(path, |held| {
        let mut file = load(path)?;
        let ticket = file
            .tickets
            .iter_mut()
            .find(|ticket| ticket.id == id)
            .ok_or_else(|| WorkloadError::NotFound(id.to_owned()))?;
        if ticket.used_at.is_some() || ticket.revoked_at.is_some() || ticket.expires_at <= now {
            return Ok(false);
        }
        ticket.revoked_at = Some(now);
        commit(path, &file, held)?;
        Ok(true)
    })
}

/// A device enrolled with a ticket.
#[derive(Debug, Clone)]
pub struct TicketEnrollment {
    /// The ticket it redeemed.
    pub ticket: String,
    /// The credential id the registry now holds.
    pub credential: String,
    /// The issued chain, PEM: the client certificate, then the CA.
    pub chain_pem: String,
    /// The satellite the credential is, for a satellite ticket.
    pub satellite: Option<String>,
}

/// Enroll the key `csr_der` certifies, authorized by the ticket `secret`.
///
/// `docs/remote.md#pairing-with-a-link`: parse the request (no side effect), consume
/// the ticket, create the CA if absent, issue, and record the credential with
/// the ticket's ceiling and lifetime.
///
/// # Errors
///
/// A malformed request (the ticket is then left unspent), a ticket that is
/// not live, or any CA, signing, or registry failure after it was consumed.
pub fn enroll_with_ticket(
    paths: &super::WorkloadPaths,
    secret: &[u8],
    csr_der: &[u8],
) -> Result<TicketEnrollment, WorkloadError> {
    let material = super::ClientMaterial::from_request_der(csr_der)?;
    let redeemed = redeem_ticket(&tickets_path(&paths.registry), secret)?;
    super::ensure_ca(&paths.ca_cert, &paths.ca_key)?;
    // A named share-only machine has no registry expiry. The certificate
    // still needs a notAfter; the longest one this authority issues is the
    // bound, and the registry, not the certificate, is what admission reads.
    let durable = redeemed.credential_expires_at == 0 && !redeemed.share.is_empty();
    let cert_expires_at = if durable {
        Timestamp::now()
            .as_second()
            .saturating_add(super::MAX_EXPIRY_SECONDS)
    } else {
        redeemed.credential_expires_at
    };
    let prepared = super::prepare_enrollment(paths, &material, cert_expires_at)?;
    let chain_pem = prepared
        .issued_chain_pem()
        .ok_or(WorkloadError::MalformedAuthority("a CSR issued no chain"))?
        .to_owned();
    let registered = if !redeemed.share.is_empty() {
        if redeemed.satellite.is_some() {
            return Err(WorkloadError::Malformed(
                "a share ticket is not a satellite ticket".to_owned(),
            ));
        }
        if redeemed.credential_expires_at == 0 {
            super::WorkloadRegistry::register_durable_share(
                &paths.registry,
                prepared.public_key(),
                &redeemed.share,
            )?
        } else {
            super::WorkloadRegistry::register_share(
                &paths.registry,
                prepared.public_key(),
                &redeemed.share,
                redeemed.credential_expires_at,
            )?
        }
    } else if let Some(name) = &redeemed.satellite {
        // The ticket names the role: a satellite credential, admitted only on
        // the satellite ALPN (ADR-0182).
        super::WorkloadRegistry::register_satellite(
            &paths.registry,
            prepared.public_key(),
            name,
            redeemed.credential_expires_at,
        )?
    } else {
        // A device ticket is how a person pairs a phone or desktop: its
        // credential is a human principal (ADR-0163 §6), whatever ceiling the
        // ticket carries.
        prepared.commit_replacing(
            &paths.registry,
            redeemed.scopes,
            redeemed.credential_expires_at,
            None,
            Some(super::EnrolledFor::Human),
        )?
    };
    Ok(TicketEnrollment {
        ticket: redeemed.id,
        credential: registered.id,
        chain_pem,
        satellite: redeemed.satellite,
    })
}

fn load(path: &Path) -> Result<TicketFile, WorkloadError> {
    let Some((_, raw)) = secure_file::read_stable(path, FileRole::Tickets)? else {
        return Ok(TicketFile {
            version: STORE_VERSION,
            tickets: Vec::new(),
        });
    };
    let file: TicketFile = serde_json::from_slice(&raw)
        .map_err(|error| WorkloadError::Malformed(format!("enrollment tickets: {error}")))?;
    if file.version != STORE_VERSION {
        return Err(WorkloadError::Malformed(
            "enrollment tickets: unknown version".to_owned(),
        ));
    }
    Ok(file)
}

fn commit(
    path: &Path,
    file: &TicketFile,
    held: &secure_file::HeldLock<'_>,
) -> Result<(), WorkloadError> {
    let mut bytes = serde_json::to_vec_pretty(file)
        .map_err(|error| WorkloadError::Malformed(error.to_string()))?;
    bytes.push(b'\n');
    secure_file::atomic_replace(path, &bytes, held)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(
            dir.path(),
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
        )
        .unwrap();
        let path = dir.path().join(TICKETS_FILE);
        (dir, path)
    }

    fn scopes() -> Vec<String> {
        vec!["observe,input@host".to_owned()]
    }

    #[test]
    fn a_ticket_redeems_once_and_the_store_holds_only_its_hash() {
        let (_dir, path) = store();
        let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
        let secret = hex::decode(&minted.secret_hex).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains(&minted.secret_hex),
            "the secret is never stored"
        );
        assert!(!format!("{minted:?}").contains(&minted.secret_hex));

        let redeemed = redeem_ticket(&path, &secret).unwrap();
        assert_eq!(redeemed.id, minted.id);
        assert_eq!(redeemed.scopes, scopes());
        assert!(redeemed.credential_expires_at > Timestamp::now().as_second() + 3000);

        // Adversarial: replay of a consumed ticket.
        assert!(matches!(
            redeem_ticket(&path, &secret),
            Err(WorkloadError::NotFound(_))
        ));
    }

    #[test]
    fn an_unknown_or_expired_ticket_is_refused_alike() {
        let (_dir, path) = store();
        let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
        assert!(matches!(
            redeem_ticket(&path, &[0_u8; TICKET_BYTES]),
            Err(WorkloadError::NotFound(_))
        ));
        // Expire it in place.
        let mut file = load(&path).unwrap();
        file.tickets[0].expires_at = Timestamp::now().as_second() - 1;
        secure_file::with_lock(&path, |held| commit(&path, &file, held)).unwrap();
        let secret = hex::decode(&minted.secret_hex).unwrap();
        assert!(matches!(
            redeem_ticket(&path, &secret),
            Err(WorkloadError::NotFound(_))
        ));
    }

    #[test]
    fn concurrent_redemptions_of_one_ticket_admit_exactly_one() {
        let (_dir, path) = store();
        let minted = mint_ticket(&path, scopes(), 3600, 600).unwrap();
        let secret = hex::decode(&minted.secret_hex).unwrap();
        let winners = std::thread::scope(|scope| {
            #[allow(
                clippy::needless_collect,
                reason = "every redeemer is spawned before any is joined"
            )]
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| redeem_ticket(&path, &secret).is_ok()))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .filter(|won| *won)
                .count()
        });
        assert_eq!(winners, 1);
    }

    #[test]
    fn a_revoked_ticket_is_refused_and_a_spent_one_is_not_revoked() {
        let (_dir, path) = store();
        let minted = mint_satellite_ticket(&path, "sandbox", 3600, 600).unwrap();
        assert!(is_ticket_id(&minted.id), "{}", minted.id);
        assert!(revoke_ticket(&path, &minted.id).unwrap());
        assert!(!revoke_ticket(&path, &minted.id).unwrap(), "idempotent");
        let secret = hex::decode(&minted.secret_hex).unwrap();
        assert!(matches!(
            redeem_ticket(&path, &secret),
            Err(WorkloadError::NotFound(_))
        ));

        let spent = mint_satellite_ticket(&path, "sandbox", 3600, 600).unwrap();
        let redeemed = redeem_ticket(&path, &hex::decode(&spent.secret_hex).unwrap()).unwrap();
        assert_eq!(redeemed.satellite.as_deref(), Some("sandbox"));
        assert!(redeemed.scopes.is_empty());
        assert!(!revoke_ticket(&path, &spent.id).unwrap());
        assert!(matches!(
            revoke_ticket(&path, "t-00000000"),
            Err(WorkloadError::NotFound(_))
        ));
    }

    #[test]
    fn satellite_tickets_refuse_bad_names_and_ticket_ids_are_strict() {
        let (_dir, path) = store();
        for name in ["", "a/b", "a:b", "tab\there"] {
            assert!(
                mint_satellite_ticket(&path, name, 3600, 600).is_err(),
                "{name:?}"
            );
        }
        for id in ["t-0123abcd", "t-ffffffff"] {
            assert!(is_ticket_id(id), "{id}");
        }
        for id in ["t-0123ABCD", "t-0123abc", "sha256:00", "t-0123abcde"] {
            assert!(!is_ticket_id(id), "{id}");
        }
    }

    #[test]
    fn minting_refuses_bad_scopes_and_lifetimes() {
        let (_dir, path) = store();
        assert!(mint_ticket(&path, vec!["nope@global".to_owned()], 3600, 600).is_err());
        assert!(mint_ticket(&path, scopes(), 0, 600).is_err());
        assert!(mint_ticket(&path, scopes(), 3600, 0).is_err());
    }
}

#[cfg(test)]
mod frozen {
    #[test]
    fn enrollment_tickets() {
        phux_frozen::json::<super::TicketFile>("enrollment-tickets").check();
    }
}

//! Validation of scopes, expiry, and satellite names; credential ids; and
//! the default material paths.

use std::path::PathBuf;

use jiff::Timestamp;
use phux_protocol::scope::{EffectiveScopeSet, ScopeGrant, TerminalScopeSet};
use phux_protocol::share::ShareScope;
use sha2::{Digest, Sha256};

use super::{
    DIGEST_PREFIX, MAX_EXPIRY_SECONDS, MAX_SHARE_TTL_SECONDS, SHARE_EXPIRY_SLACK_SECONDS,
    WorkloadError,
};

/// A satellite name obeys the federation host-key rules (`docs/remote.md`).
///
/// It is 1..=255 UTF-8 bytes, no NUL or control character. A `/` or `:` is
/// refused too, as `phux host` refuses them in a registry name.
///
/// # Errors
///
/// [`WorkloadError::Malformed`].
pub fn validate_satellite_name(name: &str) -> Result<(), WorkloadError> {
    let valid = !name.is_empty()
        && name.len() <= 255
        && !name.chars().any(|c| c.is_control() || c == '/' || c == ':');
    if valid {
        Ok(())
    } else {
        Err(WorkloadError::Malformed(
            "a satellite name is 1 to 255 bytes with no control character, '/', or ':'".to_owned(),
        ))
    }
}

/// An organization name, as a managed record carries it and
/// `workload-org-roots/<org>.pem` names its roots: 1 to 63 of `a-z`, `0-9`,
/// and `-`.
///
/// # Errors
///
/// [`WorkloadError::Malformed`].
pub fn validate_org_name(org: &str) -> Result<(), WorkloadError> {
    let valid = (1..=63).contains(&org.len())
        && org
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(WorkloadError::Malformed(
            "an organization name is 1 to 63 of a-z, 0-9, and '-'".to_owned(),
        ))
    }
}

/// A credential's subject, the person or agent its key belongs to: 1 to
/// 256 characters, none of them a control character.
///
/// # Errors
///
/// [`WorkloadError::Malformed`].
pub fn validate_subject(subject: &str) -> Result<(), WorkloadError> {
    let valid =
        (1..=256).contains(&subject.chars().count()) && !subject.chars().any(char::is_control);
    if valid {
        Ok(())
    } else {
        Err(WorkloadError::Malformed(
            "a subject is 1 to 256 characters with no control character".to_owned(),
        ))
    }
}

/// Every scope must parse, there must be at least one, and together they
/// must fit one canonical set. One bad string refuses the whole record:
/// there is no partial grant.
///
/// # Errors
///
/// [`WorkloadError::NoScopes`], the first [`WorkloadError::InvalidScope`],
/// or [`WorkloadError::Malformed`] for more than 64 distinct selectors.
pub fn validate_scopes(scopes: &[String]) -> Result<(), WorkloadError> {
    if scopes.iter().any(|scope| ShareScope::parse(scope).is_ok()) {
        return Err(WorkloadError::Malformed(
            "a terminal credential never carries a share grant".to_owned(),
        ));
    }
    parse_ceiling(scopes).map(drop)
}

/// A share grant's absolute expiry is in the future and at most
/// [`MAX_SHARE_TTL_SECONDS`] away. There is no non-expiring share grant.
///
/// # Errors
///
/// [`WorkloadError::InvalidShareExpiry`].
pub fn validate_share_expiry(expires_at: i64) -> Result<(), WorkloadError> {
    let now = Timestamp::now().as_second();
    match expires_at.checked_sub(now) {
        Some(ttl) if (1..=MAX_SHARE_TTL_SECONDS).contains(&ttl) => Ok(()),
        _ => Err(WorkloadError::InvalidShareExpiry),
    }
}

/// Parse share-grant grammar into scopes that all name one folder.
///
/// `expires_at` of `Some` is the grant's absolute expiry. An expiry in the
/// past still loads, so a spent grant stays on record. One further than
/// twelve hours plus [`SHARE_EXPIRY_SLACK_SECONDS`] is refused, so a clock
/// skew of a minute does not reject a grant minted at the cap. `None` is a
/// named share-only machine:
/// the credential lasts until it is revoked, and the scopes carry no expiry.
///
/// # Errors
///
/// [`WorkloadError::InvalidShareGrant`], [`WorkloadError::InvalidShareExpiry`]
/// when `expires_at` is negative or past the cap, or [`WorkloadError::Malformed`] when the
/// grants name more than one folder or repeat.
pub(super) fn share_scopes(
    grants: &[String],
    expires_at: Option<i64>,
) -> Result<Vec<ShareScope>, WorkloadError> {
    let expires = match expires_at {
        None => None,
        Some(expires_at) => {
            let expires =
                u64::try_from(expires_at).map_err(|_| WorkloadError::InvalidShareExpiry)?;
            let now = Timestamp::now().as_second();
            let horizon = now
                .saturating_add(MAX_SHARE_TTL_SECONDS)
                .saturating_add(SHARE_EXPIRY_SLACK_SECONDS);
            if expires_at > horizon {
                return Err(WorkloadError::InvalidShareExpiry);
            }
            Some(expires)
        }
    };
    if grants.is_empty() {
        return Err(WorkloadError::NoScopes);
    }
    if grants.len() > 64 {
        return Err(WorkloadError::Malformed(
            "a share credential holds at most 64 grants".to_owned(),
        ));
    }
    let mut scopes: Vec<ShareScope> = Vec::with_capacity(grants.len());
    for grant in grants {
        let scope = ShareScope::parse(grant)
            .map_err(|_| WorkloadError::InvalidShareGrant)?
            .with_expiry(expires);
        if let Some(first) = scopes.first() {
            if scope.share != first.share {
                return Err(WorkloadError::Malformed(
                    "a share credential names one share folder".to_owned(),
                ));
            }
            if scopes
                .iter()
                .any(|have| have.prefix == scope.prefix && have.access == scope.access)
            {
                return Err(WorkloadError::Malformed(
                    "a share credential repeats a grant".to_owned(),
                ));
            }
        }
        scopes.push(scope);
    }
    Ok(scopes)
}

pub(super) fn parse_ceiling(scopes: &[String]) -> Result<TerminalScopeSet, WorkloadError> {
    if scopes.is_empty() {
        return Err(WorkloadError::NoScopes);
    }
    let ceiling = TerminalScopeSet::parse_all(scopes).map_err(|(index, rule)| {
        rule.map_or_else(
            || {
                WorkloadError::Malformed(
                    "a scope ceiling names more than 64 distinct selectors".to_owned(),
                )
            },
            |reason| WorkloadError::InvalidScope {
                index: index + 1,
                reason,
            },
        )
    })?;
    refuse_restartable_ids(scopes)?;
    // Admission mints exactly this effective set, so a
    // ceiling it cannot hold is refused here, at enrollment and load, rather
    // than at every HELLO.
    EffectiveScopeSet::unattenuated(&ceiling).map_err(|_| {
        WorkloadError::Malformed("a scope ceiling encodes larger than section 5 allows".to_owned())
    })?;
    Ok(ceiling)
}

/// Refuse `group:` and `terminal:` selectors in a persisted ceiling: the ids
/// they name restart with the server, so a registry record would come to name
/// a different session or Terminal. The keyed
/// `session:` and `resource:` selectors name records that outlive it.
fn refuse_restartable_ids(scopes: &[String]) -> Result<(), WorkloadError> {
    let restartable = |scope: &String| {
        ScopeGrant::parse(scope).is_ok_and(|grant| grant.selector.names_process_id())
    };
    scopes.iter().position(restartable).map_or(Ok(()), |index| {
        Err(WorkloadError::UnstableSelector { index: index + 1 })
    })
}

/// An expiry must lie after now and within [`MAX_EXPIRY_SECONDS`].
///
/// # Errors
///
/// [`WorkloadError::InvalidExpiry`].
pub fn validate_expiry(expires_at: i64) -> Result<(), WorkloadError> {
    let now = Timestamp::now().as_second();
    if expires_at > now && expires_at - now <= MAX_EXPIRY_SECONDS {
        Ok(())
    } else {
        Err(WorkloadError::InvalidExpiry)
    }
}

/// Canonical workload credential id for a raw public key.
#[must_use]
pub fn credential_id(public_key: &[u8]) -> String {
    format!("{DIGEST_PREFIX}{}", hex::encode(Sha256::digest(public_key)))
}

/// Whether `id` is `sha256:` followed by exactly 64 lowercase hex digits.
#[must_use]
pub fn is_canonical_credential_id(id: &str) -> bool {
    id.strip_prefix(DIGEST_PREFIX).is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Overwrite a buffer that held key material before it is dropped. Best
/// effort: an allocator or a crypto library may already hold another copy.
pub fn scrub(buffer: &mut [u8]) {
    buffer.fill(0);
    std::hint::black_box(buffer);
}

/// Default persisted CA certificate path.
#[must_use]
pub fn default_ca_cert_path() -> PathBuf {
    crate::telemetry::state_dir().join("workload-ca.pem")
}

/// Default persisted CA private-key path.
#[must_use]
pub fn default_ca_key_path() -> PathBuf {
    crate::telemetry::state_dir().join("workload-ca.key")
}

/// Default persisted workload-key registry path.
#[must_use]
pub fn default_registry_path() -> PathBuf {
    crate::telemetry::state_dir().join("workload-keys")
}

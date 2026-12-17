use super::plan::fixed_32;
use super::*;

pub(super) fn ensure_coordinator_id(conn: &Connection) -> Result<CoordinatorId, Error> {
    if let Some(row) = load_authority_row(conn)? {
        return Ok(row.coordinator_id);
    }
    let coordinator_id = CoordinatorId::generate()?;
    conn.execute(
        "INSERT INTO authority (singleton, coordinator_id) VALUES (1, ?1)",
        params![coordinator_id.as_bytes().as_slice()],
    )?;
    Ok(coordinator_id)
}

pub(super) fn load_projection(conn: &Connection) -> Result<Projection, Error> {
    let mut projection = Projection::new();
    loop {
        let events = event::read_after(conn, projection.event_cut(), event::MAX_EVENT_PAGE)?;
        if events.is_empty() {
            return Ok(projection);
        }
        for event in &events {
            projection.apply(event)?;
        }
    }
}

pub(super) fn load_authority_row(conn: &Connection) -> Result<Option<AuthorityRow>, Error> {
    let raw = conn
        .query_row(
            "SELECT coordinator_id, authority_epoch, activation_sequence,
                    fencing_token_sha256, incarnation_id, expires_at
             FROM authority WHERE singleton = 1",
            [],
            |row| {
                Ok(RawAuthority {
                    coordinator_id: row.get(0)?,
                    epoch: row.get(1)?,
                    activation_sequence: row.get(2)?,
                    token: row.get(3)?,
                    incarnation_id: row.get(4)?,
                    expires_at: row.get(5)?,
                })
            },
        )
        .optional()?;
    raw.map(decode_authority).transpose()
}

pub(super) struct RawAuthority {
    coordinator_id: Vec<u8>,
    epoch: Option<i64>,
    activation_sequence: Option<i64>,
    token: Option<Vec<u8>>,
    incarnation_id: Option<Vec<u8>>,
    expires_at: Option<i64>,
}

pub(super) fn decode_authority(raw: RawAuthority) -> Result<AuthorityRow, Error> {
    let coordinator_id = CoordinatorId::from_slice(&raw.coordinator_id)?;
    let activation = match (
        raw.epoch,
        raw.activation_sequence,
        raw.token,
        raw.incarnation_id,
        raw.expires_at,
    ) {
        (None, None, None, None, None) => None,
        (
            Some(epoch),
            Some(activation_sequence),
            Some(token),
            Some(incarnation_id),
            Some(expires_at),
        ) => {
            IncarnationId::from_slice(&incarnation_id)?;
            Some(Activation {
                epoch: AuthorityEpoch::new(sql_u64(epoch)?)?,
                sequence: sql_u64(activation_sequence)?,
                fencing_token_sha256: fixed_32(&token, "fencing token hash")?,
                expires_at: sql_u64(expires_at)?,
            })
        }
        _ => {
            return Err(Error::Corrupt(
                "authority activation columns are half set".to_owned(),
            ));
        }
    };
    Ok(AuthorityRow {
        coordinator_id,
        activation,
    })
}

pub(super) fn proposed_epoch(
    row: &AuthorityRow,
    witness: &dyn AuthorityWitness,
    coordinator_id: CoordinatorId,
) -> Result<AuthorityEpoch, Error> {
    let stored = row
        .activation
        .as_ref()
        .map_or(0, |activation| activation.epoch.get());
    let witnessed = witness
        .last_epoch(coordinator_id)?
        .map_or(0, AuthorityEpoch::get);
    let proposed = stored
        .max(witnessed)
        .checked_add(1)
        .ok_or(Error::CounterOverflow {
            counter: "AuthorityEpoch",
        })?;
    AuthorityEpoch::new(proposed)
}

pub(super) fn check_certificate(
    certificate: &ActivationCertificate,
    request: &ActivationRequest,
    now: u64,
    stored_sequence: Option<u64>,
) -> Result<(), Error> {
    if !certificate.certifies(request) {
        return Err(Error::ActivationRefused(
            ActivationRefusal::CertificateMismatch,
        ));
    }
    if certificate.activation_sequence.get() <= stored_sequence.unwrap_or(0) {
        return Err(Error::ActivationRefused(
            ActivationRefusal::CertificateMismatch,
        ));
    }
    let lifetime = certificate.expires_at.saturating_sub(certificate.issued_at);
    if lifetime == 0 || lifetime > MAX_CERTIFICATE_SECS {
        return Err(Error::ActivationRefused(
            ActivationRefusal::CertificateMismatch,
        ));
    }
    if certificate.is_expired(now) {
        return Err(Error::ActivationRefused(
            ActivationRefusal::CertificateExpired,
        ));
    }
    Ok(())
}

pub(super) fn verify_authority_row(
    conn: &Connection,
    guard: &AuthorityGuard,
    now: u64,
) -> Result<(), Error> {
    let row = load_authority_row(conn)?.ok_or(Error::NotActivated)?;
    if row.coordinator_id != guard.coordinator_id {
        return Err(Error::StaleAuthority(StaleReason::Mismatched));
    }
    let Some(activation) = row.activation else {
        return Err(Error::NotActivated);
    };
    if activation.epoch != guard.authority_epoch
        || activation.sequence != guard.activation_sequence.get()
        || activation.fencing_token_sha256 != guard.fencing_token_sha256
    {
        return Err(Error::StaleAuthority(StaleReason::Mismatched));
    }
    if now >= activation.expires_at {
        return Err(Error::StaleAuthority(StaleReason::Expired));
    }
    Ok(())
}

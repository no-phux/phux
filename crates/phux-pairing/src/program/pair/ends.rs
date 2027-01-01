//! Who has a way in, what becomes of it, and the answer to a device that waits.

use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use phux_edge::auth;
use phux_edge::workload::tickets::{self, Claim};
use phux_edge::workload::{WorkloadError, WorkloadRegistry};
use serde_json::{Value, json};

use super::{Desk, No, Said, no};
use crate::commands::json_err::codes;
use crate::commands::pair::{answer_claim, format_rfc3339, guest_rows, listed_time, waits_still};

pub(super) fn prune(tokens: &Path, unused_for: u64) -> Said {
    let unused_for = i64::try_from(unused_for).map(SignedDuration::from_secs);
    let fits = unused_for
        .ok()
        .filter(|ago| Timestamp::now().checked_sub(*ago).is_ok());
    let unused_for = fits.ok_or_else(|| no("--unused-for is too long"))?;
    let pruned = auth::prune_unused(tokens, unused_for)?;
    Ok(json!({ "revoked": pruned.revoked_ids, "durable": pruned.is_durable() }))
}

impl Desk {
    pub(super) fn list(&self, tokens: &Path) -> Said {
        let credentials: Vec<Value> = auth::list_credentials(tokens)?
            .iter()
            .map(|row| {
                json!({
                    "id": row.id,
                    "issued_at": listed_time(row.issued_at),
                    "last_seen": row.last_seen.map(listed_time),
                    "revoked": row.revoked,
                    "generation": row.generation,
                    "expires_at": row.expires_at.map(listed_time),
                    "link_expires_at": row.first_use_by.map(listed_time),
                })
            })
            .collect();
        // A newer phux may have written them, and the others are none of its concern.
        let (guests, why) = match tickets::guests(&self.paths.registry, tokens) {
            Ok(guests) => (Some(guest_rows(&guests)), None),
            Err(why) => (None, Some(why.to_string())),
        };
        Ok(json!({ "credentials": credentials, "guests": guests, "why_no_guests": why }))
    }

    pub(super) fn rotate(&self, tokens: &Path, id: &str, overlap: u32) -> Said {
        self.allowed()?;
        let overlap = SignedDuration::from_secs(overlap.into());
        let made = auth::rotate_credential(tokens, id, overlap)?;
        Ok(json!({
            "id": made.id,
            "generation": made.generation,
            "token": made.secret(),
            "durable": made.is_durable(),
        }))
    }

    /// The id says what it is of: a certificate, a link or a guest, or a token.
    pub(super) fn revoke(&self, tokens: &Path, id: &str) -> Said {
        let registry = &self.paths.registry;
        if id.starts_with("sha256:") {
            let ended = WorkloadRegistry::revoke(registry, id).map_err(|why| of_a_key(&why))?;
            return Ok(json!({
                "kind": "certificate",
                "newly": ended.newly_revoked,
                "revoked_at": ended.revoked_at,
                "revoked_at_text": Timestamp::from_second(ended.revoked_at)
                    .map_or_else(|_| ended.revoked_at.to_string(), format_rfc3339),
                "generation": ended.generation,
            }));
        }
        if !tickets::is_ticket_id(id) {
            let ended = auth::revoke_credential(tokens, id)?;
            return Ok(json!({ "kind": "token", "durable": ended.is_durable() }));
        }
        // It says so too when they can't be read.
        if !matches!(tickets::has_ticket(&self.tickets(), id), Ok(false)) {
            let newly = tickets::revoke_ticket(&self.tickets(), id);
            let newly = newly.map_err(|why| of_a_key(&why))?;
            return Ok(json!({ "kind": "ticket", "newly": newly }));
        }
        let guests = tickets::guests(registry, tokens)?;
        let guest = guests.into_iter().find(|guest| guest.id == id);
        let guest = guest.ok_or_else(|| no(format!("no link or guest is called {id}")))?;
        let newly = tickets::end_guest(registry, tokens, id)?;
        Ok(json!({ "kind": "guest", "newly": newly, "name": guest.name, "called": guest.called }))
    }

    pub(super) fn claims(&self) -> Said {
        let claims = tickets::claims(&self.tickets())?;
        let claims: Vec<Value> = claims
            .iter()
            .map(|claim| {
                json!({
                    "ticket": claim.ticket,
                    "code": claim.code,
                    "bearer": claim.bearer,
                    "claimed_at": claim.claimed_at,
                    "approved": claim.approved,
                })
            })
            .collect();
        Ok(json!({ "claims": claims }))
    }

    /// The person's answer to the device that claimed `ticket`.
    pub(super) fn answer(&self, tokens: &Path, ticket: &str, approve: bool) -> Said {
        if approve {
            self.allowed()?;
        }
        let of_it = |claim: &Claim| claim.ticket == ticket;
        let claim = tickets::claims(&self.tickets())?.into_iter().find(of_it);
        let claim = claim.ok_or_else(|| no("no device claimed that link"))?;
        let says = |approve| answer_claim(&self.tickets(), tokens, &claim, approve).map_err(no);
        // Its bearer is let go before the yes is written down, so a yes that
        // comes too late is none.
        if approve && !waits_still(&claim) {
            if claim.approved.is_none() {
                says(false)?;
            }
            return Ok(json!({ "answered": false }));
        }
        Ok(json!({ "answered": says(approve)? }))
    }
}

fn of_a_key(why: &WorkloadError) -> No {
    No {
        code: codes::WORKLOAD,
        message: why.to_string(),
        hint: if matches!(why, WorkloadError::NotFound(_)) {
            "a renewed key has another id; `phux workload list` lists who gets in"
        } else {
            ""
        },
    }
}

//! `phux pair ls|prune|rotate|revoke|confirm|reject`: edit the stores, no server.

use std::process::ExitCode;

use phux_server::workload::{WorkloadPaths, tickets};

use super::PairAction;

pub(super) fn run_credential_action(
    tokens: &std::path::Path,
    action: PairAction,
    json: bool,
) -> ExitCode {
    match action {
        PairAction::Ls => run_pair_ls(tokens, json),
        PairAction::Prune { unused_for } => run_pair_prune(tokens, unused_for.get(), json),
        PairAction::Rotate {
            credential_id,
            overlap_seconds,
        } => run_pair_rotate(tokens, &credential_id, overlap_seconds.secs_i64(), json),
        PairAction::Revoke { credential_id } => run_pair_revoke(tokens, &credential_id, json),
        PairAction::Confirm { code } => super::confirm::run_decide(tokens, &code, true, json),
        PairAction::Reject { code } => super::confirm::run_decide(tokens, &code, false, json),
    }
}

fn run_pair_ls(tokens: &std::path::Path, json: bool) -> ExitCode {
    let rows = match phux_server::auth::list_credentials(tokens) {
        Ok(rows) => rows,
        Err(error) => {
            error!("pair ls: {error}");
            return ExitCode::FAILURE;
        }
    };
    let guests = match super::guest::all(tokens) {
        Ok(guests) => Some(guests),
        // A newer phux may have written it, and the others are none of its concern.
        Err(why) => {
            warn!("pair ls: who is invited to one block can't be read: {why}");
            None
        }
    };
    let now = jiff::Timestamp::now();
    let tailnet_owner = tailnet_owner_mode();
    if json {
        let credentials: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "id": row.id,
                    "issued_at": rfc3339(row.issued_at),
                    "last_seen": row.last_seen.map(rfc3339),
                    "revoked": row.revoked,
                    "generation": row.generation,
                    "expires_at": row.expires_at.map(rfc3339),
                    "link_expires_at": row.first_use_by.map(rfc3339),
                    "status": status(row, now).0,
                })
            })
            .collect();
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "ls",
            "tokens_path": tokens.display().to_string(),
            "tailnet_owner": tailnet_owner,
            "credentials": credentials,
            "guests": guests.as_deref().map(super::guest::rows),
        }));
    }
    if tailnet_owner {
        outln!("Your own tailnet devices connect without a token ([policy] tailnet-owner = true).");
    }
    let guests = guests.unwrap_or_default();
    // The token of a guest is in their own line below.
    let is_guests = |id: &str| {
        guests
            .iter()
            .any(|guest| guest.bearer.as_deref() == Some(id))
    };
    let rows: Vec<_> = rows.into_iter().filter(|row| !is_guests(&row.id)).collect();
    if rows.is_empty() {
        outln!("No credentials in {}.", tokens.display());
        super::guest::list(&guests);
        return ExitCode::SUCCESS;
    }
    outln!(
        "{:<36}  {:<20}  {:<20}  {}",
        "ID",
        "MINTED",
        "LAST SEEN",
        "STATUS"
    );
    for row in rows {
        let minted = row.issued_at.strftime("%Y-%m-%d %H:%M:%S").to_string();
        let seen = row.last_seen.map_or_else(
            || "never".to_owned(),
            |t| t.strftime("%Y-%m-%d %H:%M:%S").to_string(),
        );
        let (status, until) = status(&row, now);
        let until = until.map_or_else(String::new, |t| {
            format!(" (until {})", t.strftime("%Y-%m-%d %H:%M:%S"))
        });
        outln!(
            "{:<36}  {:<20}  {:<20}  {status}{until}",
            row.id,
            minted,
            seen
        );
    }
    super::guest::list(&guests);
    ExitCode::SUCCESS
}

/// Whether `[policy] tailnet-owner` is on in this machine's config: the
/// owner's own tailnet devices need no credential from this list. An
/// unreadable config reads as off; `phux doctor` reports it.
/// `at` as `pair ls --json` has always written it: fraction digits in whole
/// groups of three (none, milli, micro or nano) and a `+00:00` offset.
fn rfc3339(at: jiff::Timestamp) -> String {
    let digits = match at.subsec_nanosecond() {
        0 => 0,
        nanos if nanos % 1_000_000 == 0 => 3,
        nanos if nanos % 1_000 == 0 => 6,
        _ => 9,
    };
    let text = format!("{at:.digits$}");
    text.strip_suffix('Z')
        .map_or_else(|| text.clone(), |stamp| format!("{stamp}+00:00"))
}

fn tailnet_owner_mode() -> bool {
    phux_config::loader::load_from(&phux_config::loader::config_path())
        .is_ok_and(|config| config.policy.tailnet_owner)
}

/// `revoked`, `expired`, `unused` (never admitted), or `active`, and the
/// instant it stops working when one is set (#2398).
fn status(
    row: &phux_server::auth::CredentialSummary,
    now: jiff::Timestamp,
) -> (&'static str, Option<jiff::Timestamp>) {
    let until = match (row.first_use_by, row.expires_at) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let status = if row.revoked {
        "revoked"
    } else if until.is_some_and(|until| now >= until) {
        "expired"
    } else if row.last_seen.is_none() {
        "unused"
    } else {
        "active"
    };
    (status, until.filter(|_| !row.revoked))
}

fn run_pair_prune(
    tokens: &std::path::Path,
    unused_for: std::time::Duration,
    json: bool,
) -> ExitCode {
    let Ok(duration) = jiff::SignedDuration::try_from(unused_for) else {
        error!("pair prune: --unused-for is too long");
        return ExitCode::from(crate::exit_codes::EXIT_USAGE);
    };
    let outcome = match phux_server::auth::prune_unused(tokens, duration) {
        Ok(outcome) => outcome,
        Err(error) => {
            error!("pair prune: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !outcome.is_durable() {
        warn!(
            "pair prune: revocation is active, but the store directory could not be synced; do not retry"
        );
    }
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "prune",
            "unused_for": super::super::duration::human(
                u64::try_from(unused_for.as_millis()).unwrap_or(u64::MAX)
            ),
            "revoked": outcome.revoked_ids,
            "tokens_path": tokens.display().to_string(),
        }));
    }
    if outcome.revoked_ids.is_empty() {
        outln!("No unused credentials to prune in {}.", tokens.display());
    } else {
        outln!(
            "Revoked {} unused credential(s):",
            outcome.revoked_ids.len()
        );
        for id in &outcome.revoked_ids {
            outln!("  {id}");
        }
    }
    ExitCode::SUCCESS
}

fn run_pair_rotate(
    tokens: &std::path::Path,
    credential_id: &str,
    overlap_seconds: i64,
    json: bool,
) -> ExitCode {
    let overlap = jiff::SignedDuration::from_secs(overlap_seconds);
    let rotated = match phux_server::auth::rotate_credential(tokens, credential_id, overlap) {
        Ok(rotated) => rotated,
        Err(error) => {
            error!("pair rotate: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !rotated.is_durable() {
        warn!(
            "pair rotate: rotation is active, but the store directory could not be synced; do not retry"
        );
    }
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "rotate",
            "credential_id": rotated.id,
            "generation": rotated.generation,
            "token": rotated.secret(),
            "overlap_seconds": overlap_seconds,
            "tokens_path": tokens.display().to_string(),
        }));
    }
    outln!(
        "Rotated credential {} to generation {}.",
        rotated.id,
        rotated.generation
    );
    outln!(
        "Previous generations remain valid for at most {overlap_seconds} seconds and never beyond their absolute expiry."
    );
    outln!(
        "Live sessions still on a previous generation are disconnected when that overlap ends; rotate with --overlap-seconds (up to 86400) to give devices longer to pick up the new token."
    );
    outln!();
    outln!("Pairing token (a secret — give it to the device once):");
    outln!("  {}", rotated.secret());
    outln!();
    outln!("Token written to {}", tokens.display());
    ExitCode::SUCCESS
}

/// A link that was not used yet, or a guest, who keeps the id of theirs.
fn revoke_ticket(tokens: &std::path::Path, id: &str, json: bool) -> ExitCode {
    let registry = WorkloadPaths::from_env().registry;
    match tickets::has_ticket(&tickets::tickets_path(&registry), id) {
        Ok(false) => super::guest::revoke(tokens, id, json),
        // It says so too when they can't be read.
        Ok(true) | Err(_) => crate::commands::workload::run_action(
            crate::commands::workload::WorkloadAction::Revoke {
                credential_id: id.to_owned(),
            },
            json,
        ),
    }
}

fn run_pair_revoke(tokens: &std::path::Path, credential_id: &str, json: bool) -> ExitCode {
    // Bearer ids never carry the digest prefix; an enrolled certificate's
    // always does. Its revocation lives in the workload registry.
    if credential_id.starts_with("sha256:") {
        return crate::commands::workload::run_action(
            crate::commands::workload::WorkloadAction::Revoke {
                credential_id: credential_id.to_owned(),
            },
            json,
        );
    }
    if tickets::is_ticket_id(credential_id) {
        return revoke_ticket(tokens, credential_id, json);
    }
    let outcome = match phux_server::auth::revoke_credential(tokens, credential_id) {
        Ok(outcome) => outcome,
        Err(error) => {
            error!("pair revoke: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !outcome.is_durable() {
        warn!(
            "pair revoke: revocation is active, but the store directory could not be synced; do not retry"
        );
    }
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "revoke",
            "credential_id": credential_id,
            "tokens_path": tokens.display().to_string(),
        }));
    }
    outln!("Revoked credential {credential_id}.");
    outln!(
        "A running server refuses it from its next connection attempt and ends its live connections; no restart is needed."
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};
    use phux_server::auth::CredentialSummary;

    #[test]
    fn json_timestamps_read_as_chrono_wrote_them() {
        let at = |nanos| Timestamp::new(1_800_000_000, nanos).unwrap();
        assert_eq!(super::rfc3339(at(0)), "2027-01-15T08:00:00+00:00");
        assert_eq!(
            super::rfc3339(at(500_000_000)),
            "2027-01-15T08:00:00.500+00:00"
        );
        assert_eq!(
            super::rfc3339(at(123_456_000)),
            "2027-01-15T08:00:00.123456+00:00"
        );
        assert_eq!(
            super::rfc3339(at(123_456_789)),
            "2027-01-15T08:00:00.123456789+00:00"
        );
    }

    #[test]
    fn ls_names_unused_expired_and_revoked_links() {
        let now = Timestamp::now();
        let row = CredentialSummary {
            id: "a".to_owned(),
            issued_at: now,
            last_seen: None,
            revoked: false,
            generation: 1,
            expires_at: None,
            first_use_by: Some(now + SignedDuration::from_mins(10)),
        };
        assert_eq!(super::status(&row, now), ("unused", row.first_use_by));
        let later = now + SignedDuration::from_mins(11);
        assert_eq!(super::status(&row, later).0, "expired");
        let paired = CredentialSummary {
            last_seen: Some(now),
            first_use_by: None,
            ..row.clone()
        };
        assert_eq!(super::status(&paired, later), ("active", None));
        let revoked = CredentialSummary {
            revoked: true,
            ..row
        };
        assert_eq!(super::status(&revoked, later), ("revoked", None));
    }
}

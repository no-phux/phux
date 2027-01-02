//! Credential checks: the token store and the workload authority.

use std::path::PathBuf;

use super::Check;

/// Can the credential store the remote listeners authenticate against be
/// read? A broken store admits no device while everything local stays green.
#[must_use]
pub fn check_token_store() -> Check {
    let path = std::env::var_os("PHUX_WS_TOKENS")
        .map_or_else(phux_edge::auth::default_token_store_path, PathBuf::from);
    token_store_check(
        &path,
        phux_edge::auth::ReloadingTokenStore::load(path.clone()).err(),
    )
}

/// The pure half of [`check_token_store`].
pub(super) fn token_store_check(
    path: &std::path::Path,
    error: Option<phux_edge::auth::AuthError>,
) -> Check {
    let Some(error) = error else {
        return Check::pass(
            "token-store",
            format!("credential store at {} loads", path.display()),
        );
    };
    let remedy = if matches!(error, phux_edge::auth::AuthError::LegacyStore) {
        format!(
            "a pre-versioned store is no longer read (ADR-0179): remove {} and pair \
             every device again with `phux pair`, then restart or `phux upgrade` a server \
             that disabled its listeners at boot",
            path.display()
        )
    } else {
        format!(
            "no device can authenticate until this loads; fix the file at {} (or point \
             PHUX_WS_TOKENS elsewhere), then restart or `phux upgrade` a server that \
             disabled its listeners at boot",
            path.display()
        )
    };
    Check::fail(
        "token-store",
        format!(
            "credential store at {} cannot be loaded ({error}) — no device credential \
             can be admitted, and a server that disabled its remote listeners at boot \
             stays down until this loads",
            path.display()
        ),
        remedy,
    )
}

#[must_use]
pub fn check_workload_authority() -> Check {
    let paths = phux_edge::workload::WorkloadPaths::from_env();
    workload_authority_check(&paths.ca_cert, &paths.registry)
}

/// The pure half of [`check_workload_authority`]: the CA fingerprint and the
/// registry generation. It never reads or names the CA key.
pub(super) fn workload_authority_check(
    ca_cert: &std::path::Path,
    registry: &std::path::Path,
) -> Check {
    use phux_edge::workload::{WorkloadError, WorkloadRegistry, ca_fingerprint};
    let fingerprint = match ca_fingerprint(ca_cert) {
        Ok(fingerprint) => fingerprint,
        Err(WorkloadError::AuthorityMissing) => {
            return Check::pass(
                "workload-authority",
                "no workload CA; mTLS workload authority is not initialized",
            );
        }
        Err(error) => {
            return Check::fail(
                "workload-authority",
                format!(
                    "workload CA at {} cannot be read ({error})",
                    ca_cert.display()
                ),
                "a server in [policy] mode = \"paired\" refuses to start until the CA loads; fix the file's owner and mode, or remove the pair deliberately and re-enroll every client",
            );
        }
    };
    match WorkloadRegistry::load(registry) {
        Ok(snapshot) => {
            let now = jiff::Timestamp::now().as_second();
            let active = snapshot
                .credentials()
                .iter()
                .filter(|credential| credential.is_active_at(now))
                .count();
            let enrolled = if snapshot.is_empty() {
                "no credentials enrolled yet".to_owned()
            } else {
                format!(
                    "{active} of {} active",
                    super::count(snapshot.len(), "credential", "credentials")
                )
            };
            Check::pass(
                "workload-authority",
                format!(
                    "workload CA {fingerprint}; registry generation {}, {enrolled}",
                    snapshot.generation(),
                ),
            )
        }
        Err(error) => Check::fail(
            "workload-authority",
            format!(
                "workload CA {fingerprint}; registry at {} cannot be loaded ({error})",
                registry.display()
            ),
            "a running server admits no workload credential until the registry loads; restore it (owner-only, mode 0600) or re-enroll with `phux workload add-key`",
        ),
    }
}

#[cfg(test)]
mod tests;

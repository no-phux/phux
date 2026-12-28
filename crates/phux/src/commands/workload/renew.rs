//! `phux workload renew`: a new key for a credential, which stays what it was.

use jiff::Timestamp;
use phux_server::workload::{self, WorkloadPaths, WorkloadRegistry};
use serde_json::json;

use super::add_key::read_material;
use super::{Report, cli_error, timestamp};
use crate::commands::json_err::CliError;

/// Sign the request on stdin for `credential_id`, or put the certificate on
/// stdin in its place.
///
/// Two steps, so that whoever asks has the certificate, and has checked it,
/// before the old key ends.
pub(super) fn renew(
    paths: &WorkloadPaths,
    credential_id: &str,
    expires_in: i64,
) -> Result<Report, CliError> {
    let material = read_material(None)?;
    let expires_at = Timestamp::now().as_second().saturating_add(expires_in);
    let prepared = workload::prepare_enrollment(paths, &material, expires_at)
        .map_err(|error| cli_error(&error))?;
    let mut document = json!({
        "schema_version": 1,
        "operation": "renew",
        "credential_id": prepared.credential_id(),
        "previous_credential_id": credential_id,
        "expires_at": expires_at,
    });
    if let Some(chain) = prepared.issued_chain_pem() {
        WorkloadRegistry::check_renewable(&paths.registry, credential_id)
            .map_err(|error| cli_error(&error))?;
        document["renewed"] = json!(false);
        document["certificate_chain"] = json!(chain);
        return Ok(Report {
            document,
            prose: vec![
                format!(
                    "Signed {}. Nothing has changed yet:",
                    prepared.credential_id()
                ),
                format!(
                    "`phux workload renew {credential_id}` with this certificate on stdin puts it in place."
                ),
            ],
            payload: Some(chain.to_owned()),
        });
    }
    let renewed = prepared
        .commit_renewing(&paths.registry, credential_id, expires_at)
        .map_err(|error| cli_error(&error))?;
    document["renewed"] = json!(renewed.replaced);
    document["registry_generation"] = json!(renewed.generation);
    let first = if renewed.replaced {
        format!("{} takes the place of {credential_id}", renewed.id)
    } else {
        format!("{} is in place already", renewed.id)
    };
    Ok(Report {
        document,
        prose: vec![first, format!("  expires: {}", timestamp(expires_at))],
        payload: None,
    })
}

//! `phux workload renew`: a new key for a credential, which stays what it was.

use phux_server::workload::{self, RenewalStep, WorkloadPaths};
use serde_json::json;

use super::add_key::read_input;
use super::{Report, cli_error, timestamp};
use crate::commands::json_err::CliError;

/// Sign the request on stdin for `credential_id`, or put the certificate on
/// stdin in its place.
///
/// Two steps, so that whoever asks has the certificate, and has checked it,
/// before the old key ends.
pub(super) fn renew(paths: &WorkloadPaths, credential_id: &str) -> Result<Report, CliError> {
    let input = read_input(None)?;
    let renewal =
        workload::renew(paths, credential_id, &input.0).map_err(|error| cli_error(&error))?;
    let mut document = json!({
        "schema_version": 1,
        "operation": "renew",
        "credential_id": renewal.id,
        "previous_credential_id": credential_id,
        "expires_at": renewal.expires_at,
        "renewed": false,
    });
    let expires = format!("  expires: {}", timestamp(renewal.expires_at));
    let (first, payload) = match renewal.step {
        RenewalStep::Signed(chain) => {
            document["certificate_chain"] = json!(chain);
            let first = format!(
                "Signed {}. Nothing has changed yet: this certificate on stdin of the same command puts it in place.",
                renewal.id
            );
            (first, Some(chain))
        }
        RenewalStep::InPlace { newly, generation } => {
            document["renewed"] = json!(newly);
            document["registry_generation"] = json!(generation);
            let first = if newly {
                format!("{} takes the place of {credential_id}", renewal.id)
            } else {
                format!("{} is in place already", renewal.id)
            };
            (first, None)
        }
    };
    Ok(Report {
        document,
        prose: vec![first, expires],
        payload,
    })
}

//! A new key for this computer on another one, over ssh, with the rights of the
//! old one.
//!
//! The other computer signs the new key first and lets nobody in with it. Once
//! the entry here names it, it takes the old one's place there
//! (`phux workload renew`), so what goes wrong before that costs nothing.

use super::flow::FarHost;
use super::identity::{ClientIdentityFiles, HeldIdentity, WorkloadEnrollment};
use super::pair::json_document_in;
use super::ssh::{SSH_FAILED, SshOutput, ssh_run_with_stdin};
use super::workload::{Settlement, accept_and_store, valid_name};

/// Make a key here and have it signed for the credential `previous`. Nothing
/// changes there.
pub(crate) fn sign_renewal(
    far: &FarHost<'_>,
    workload: &WorkloadEnrollment<'_>,
    previous: &str,
) -> Result<ClientIdentityFiles, String> {
    valid_name(workload.name)?;
    let request = workload.client_request()?;
    let signed = renew(far, previous, request.csr_pem().as_bytes())?;
    accept_and_store(&request, &said(signed)?, "renew", workload)
}

/// Let the key in `fresh` take the place of `previous` there.
pub(crate) fn take_place(
    far: &FarHost<'_>,
    previous: &str,
    fresh: &ClientIdentityFiles,
) -> Result<(), String> {
    let chain = std::fs::read(&fresh.certificate)
        .map_err(|error| format!("the new certificate can't be read: {error}"))?;
    let mut taken = renew(far, previous, &chain)?;
    if taken.status.code() == Some(SSH_FAILED) {
        // Its answer may be lost and not the request. Twice is as good as once.
        taken = renew(far, previous, &chain)?;
    }
    said(taken).map(drop)
}

/// Remove the files of the key that was replaced.
pub(crate) fn forget_replaced(
    previous: String,
    held: &HeldIdentity,
    fresh: &ClientIdentityFiles,
    workload: &WorkloadEnrollment<'_>,
) -> Settlement {
    held.remove_enrolled_but(fresh, workload);
    Settlement {
        previous_credential_id: Some(previous),
        previous_revoked: Some(true),
    }
}

fn renew(far: &FarHost<'_>, previous: &str, stdin: &[u8]) -> Result<SshOutput, String> {
    let argv = [far.remote_phux, "workload", "renew", previous, "--json"];
    ssh_run_with_stdin(far.ssh_host, &argv, stdin)
}

fn said(output: SshOutput) -> Result<String, String> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    let refused = json_document_in(&output.stderr, |value| value["error"].is_object());
    let why = refused.and_then(|refused| refused["error"]["message"].as_str().map(str::to_owned));
    let why = why.unwrap_or_else(|| output.failure_detail());
    Err(format!("`phux workload renew` failed there: {why}"))
}

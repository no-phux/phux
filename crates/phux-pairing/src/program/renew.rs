//! `renew NAME`: a new key for a computer that was added over ssh. Its entry and
//! `settle NAME --renewed` come after it.

use std::process::ExitCode;

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, refuses};
use crate::commands::enroll::{self, CertificateStatus};
use crate::commands::host::{EnrollmentReport, new_key};

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let remote_phux = words
        .value("--remote-phux")?
        .unwrap_or_else(|| "phux".to_owned());
    let hardware_key = words.is("--hardware-key");
    // It tells nothing on the way.
    words.is("--quiet");
    let name = words.one("the name of a computer")?;
    let made = match new_key(&name, &remote_phux, hardware_key) {
        Ok(made) => made,
        Err((why, exit)) => return Ok(refuses(&why, exit)),
    };
    let (cert, key) = (&made.fresh.certificate, &made.fresh.private_key);
    let certificate = EnrollmentReport::new(CertificateStatus::Enrolled).to_json(Some(cert));
    Ok(answers(&json!({
        "client_cert": cert,
        "client_key": key,
        "is_hardware_key": enroll::is_hardware_key(Some(key)),
        "certificate": {
            "status": certificate["status"],
            "error": null,
            "credential_id": certificate["credential_id"],
            "expires_at": certificate["expires_at"],
        },
        "previous_credential_id": made.previous,
        "warnings": [],
    })))
}

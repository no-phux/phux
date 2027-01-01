//! Attach through `ssh HOST phux stdio-bridge`: the local client on a host
//! UDP cannot reach, with the user's ssh config, jump hosts, and keys.

use std::process::ExitCode;

use phux_client::attach::{AttachError, Dial, NoServer};

use super::remote::attach_remote;
use crate::commands::rec::RecordSpec;

/// Run the attach loop over an ssh stdio bridge to `destination`.
///
/// # Errors
///
/// Why it never attached, unreported, so the caller can try another way.
pub(crate) fn run_attach_stdio(
    destination: &str,
    remote_phux: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> Result<ExitCode, AttachError> {
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return Ok(code),
    };
    let dial = Dial::Ssh {
        destination: destination.to_owned(),
        remote_phux: remote_phux.to_owned(),
        no_server: NoServer::Start,
        askpass: None,
    };
    let result = attach_remote(&rt, &dial, session, rec);
    match result {
        Ok(()) => Ok(ExitCode::SUCCESS),
        // It has been said.
        Err(AttachError::Disconnected) => Ok(ExitCode::FAILURE),
        Err(err) => Err(err),
    }
}

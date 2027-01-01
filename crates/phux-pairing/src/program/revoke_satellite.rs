//! `revoke-satellite NAME`: a computer that had joined this one is not let in any
//! more.

use std::process::ExitCode;

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, fails};
use crate::commands::host::revoke_satellite;
use crate::commands::json_err::codes;
use crate::exit_codes::EXIT_FAILURE;

/// The answer says how many keys it had. None is no failure.
pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let name = words.one("the name of a computer")?;
    Ok(match revoke_satellite(&name) {
        Ok(revoked) => answers(&json!({"revoked": revoked})),
        Err(why) => fails(
            codes::WORKLOAD,
            &why,
            "`phux workload revoke` takes back a key by its id",
            EXIT_FAILURE,
        ),
    })
}

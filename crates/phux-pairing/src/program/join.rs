//! `join`: a key for the hub whose code is on descriptor 3.

use std::process::ExitCode;

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, refuses};
use crate::commands::host::joins;

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let code = phux_edge::process::handed()?;
    let is_mail_only = words.is("--mail-only");
    words.end()?;
    let joined = match joins(&code, is_mail_only, false) {
        Ok(joined) => joined,
        Err(no) => return Ok(refuses(&no.err, no.exit)),
    };
    let entry = joined.entry;
    Ok(answers(&json!({
        "name": entry.name,
        "hub": entry.hub,
        "server_name": entry.server_name,
        "ca_fingerprint": entry.ca_fingerprint,
        "client_cert": entry.client_cert,
        "client_key": entry.client_key,
        "credential_id": joined.credential,
        "link": entry.link.as_str(),
    })))
}

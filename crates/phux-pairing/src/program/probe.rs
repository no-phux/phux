//! `probe NAME ENDPOINT`: whether a computer that was added answers at another
//! address, with what it is dialed with now.

use std::process::ExitCode;

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, fails};
use crate::commands::enroll;
use crate::commands::json_err::codes;
use crate::commands::remote::{self, Endpoint, RemoteEntry};
use crate::exit_codes::EXIT_FAILURE;

pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let [name, endpoint] = words.names("the name of a computer and an address")?;
    let entries = match remote::load_registry() {
        Ok(entries) => entries,
        Err(why) => return Ok(fails(codes::REGISTRY, &why, "", EXIT_FAILURE)),
    };
    let Some(entry) = entries.into_iter().find(|entry| entry.name == name) else {
        let why = format!("no remote host named {}", crate::output::quoted(&name));
        let hint = "`phux host ls --role remote` lists remotes";
        return Ok(fails(codes::REGISTRY, &why, hint, EXIT_FAILURE));
    };
    let why = asks(&entry, &endpoint).err();
    Ok(answers(&json!({"answers": why.is_none(), "why": why})))
}

fn asks(entry: &RemoteEntry, endpoint: &str) -> Result<(), String> {
    let Endpoint::Quic(target) = Endpoint::parse(endpoint)? else {
        return Err("only an address with quic:// can be asked".to_owned());
    };
    let token = remote::read_token(entry)?.ok_or("there is no token for it")?;
    enroll::probe(
        &target,
        &token,
        entry.cert_fingerprint.as_deref(),
        &entry.authority_pin(),
        entry.client_identity()?,
    )
}

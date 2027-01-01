//! `relay run`, `relay pair` and `relay connect`: what `phux relay` does.

use std::process::ExitCode;

use phux_config::machine_policy::Feature;
use serde_json::{Value, json};

use super::words::Words;
use super::{Secrets, answers, refuses};
use crate::commands::json_err::{CliError, emit};
use crate::commands::locked::locked;
use crate::commands::relay::{enrolled, is_allowed_here, serve, stored};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let (verb, words) = words.next()?;
    let does = match verb.as_str() {
        "run" => serves(words)?,
        "pair" => pairs(words)?,
        "connect" => connects(words)?,
        _ => return Err(format!("`{verb}` is not known to `relay`")),
    };
    if let Some(no) = locked(Feature::Relay) {
        return Ok(refuses(&no, EXIT_USAGE));
    }
    Ok(does())
}

/// Until Ctrl-C. Whoever wanted it has become this program.
fn serves(mut words: Words) -> Result<Box<dyn FnOnce() -> ExitCode>, String> {
    let listen = words.needs("--listen")?.parse();
    let listen = listen.map_err(|_| "`--listen` needs IP:PORT")?;
    let most = words.number("--max-conns")?;
    let most = most.unwrap_or(phux_dial::relay::DEFAULT_MAX_CONNS);
    words.end()?;
    if most == 0 {
        return Err("`--max-conns` is at least 1".to_owned());
    }
    Ok(Box::new(move || match is_allowed_here() {
        Ok(()) => serve(listen, most),
        Err(why) => emit(false, &why, EXIT_FAILURE),
    }))
}

/// The token is in the answer: it is what was asked for, and is shown once.
fn pairs(mut words: Words) -> Result<Box<dyn FnOnce() -> ExitCode>, String> {
    let route = words.needs("--route")?;
    words.end()?;
    Ok(Box::new(move || {
        said(is_allowed_here().and_then(|()| enrolled(&route)))
    }))
}

/// The tunnel token is on descriptor 3.
fn connects(mut words: Words) -> Result<Box<dyn FnOnce() -> ExitCode>, String> {
    let token = phux_edge::process::handed()?;
    let pin = words.value("--cert-fingerprint")?;
    let relay = words.one("a relay")?;
    Ok(Box::new(move || {
        said(
            stored(&relay, pin.as_deref(), || Ok(token.trim().to_owned())).map(|entry| {
                json!({
                    "relay": entry.relay,
                    "token_file": entry.token_file,
                    "cert_fingerprint": entry.cert_fingerprint,
                })
            }),
        )
    }))
}

fn said(done: Result<Value, CliError>) -> ExitCode {
    match done {
        Ok(answer) => answers(&answer),
        Err(why) => refuses(&why, EXIT_FAILURE),
    }
}

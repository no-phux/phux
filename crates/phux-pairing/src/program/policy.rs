//! `policy`: what `phux policy` says, and what others say of it.

use std::process::ExitCode;

use phux_config::machine_policy::MachinePolicy;
use serde_json::json;

use super::words::Words;
use super::{Secrets, answers};
use crate::commands::policy::{Said, summary};
use crate::commands::{JsonOpt, PolicyArgs};

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let args = PolicyArgs {
        action: None,
        transport: words.value("--transport")?,
        host: words.value("--host")?,
        peer: words
            .value("--peer")?
            .map(|peer| peer.parse().map_err(|_| "`--peer` needs IP:PORT"))
            .transpose()?,
        explain: words.is("--explain"),
        listen: words.is("--listen"),
        json: JsonOpt { json: true },
    };
    words.end()?;
    let policy = MachinePolicy::read();
    let said = Said::of(&policy, &args).ok_or("that transport is not known")?;
    Ok(answers(&json!({
        "document": said.document,
        "lines": said.lines,
        "explained": said.explained,
        "warnings": policy.warnings(),
        "summary": summary(&policy),
        "is_trusted": !policy.untrusted(),
    })))
}

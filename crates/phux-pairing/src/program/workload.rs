//! `workload ACTION`: what `phux workload` does.

use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, refuses};
use crate::commands::workload::{Principal, WorkloadAction, done};
use crate::exit_codes::EXIT_FAILURE;

/// As long as `phux workload add-key` has it.
const LASTS: &str = "90d";

pub(super) fn run(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let action = action(words)?;
    Ok(match done(action) {
        Ok(report) => answers(&json!({
            "document": report.document,
            "prose": report.prose,
            "payload": report.payload,
        })),
        Err(why) => refuses(&why, EXIT_FAILURE),
    })
}

fn action(words: Words) -> Result<WorkloadAction, String> {
    let (verb, mut words) = words.next()?;
    Ok(match verb.as_str() {
        "authority" => {
            let (init, rotate) = (words.is("--init"), words.is("--rotate"));
            words.end()?;
            if init && rotate {
                return Err("`--init` and `--rotate` are two things".to_owned());
            }
            WorkloadAction::Authority { init, rotate }
        }
        "add-key" => adds(words)?,
        "list" => {
            let public_keys = words.is("--public-keys");
            words.end()?;
            WorkloadAction::List { public_keys }
        }
        "repair-paired" => WorkloadAction::RepairPaired {
            credential_id: words.one("a credential")?,
        },
        "grant" => {
            let [credential_id, scope] = words.names("a credential and a scope")?;
            WorkloadAction::Grant {
                credential_id,
                scope,
            }
        }
        "ungrant" => {
            let [credential_id, scope] = words.names("a credential and a scope")?;
            WorkloadAction::Ungrant {
                credential_id,
                scope,
            }
        }
        "renew" => WorkloadAction::Renew {
            credential_id: words.one("a credential")?,
        },
        "revoke" => WorkloadAction::Revoke {
            credential_id: words.one("a credential")?,
        },
        "sync-managed" => {
            let org = words.needs("--org")?;
            let file = words.at_most_one("a file")?.map(PathBuf::from);
            WorkloadAction::SyncManaged { org, file }
        }
        _ => return Err(format!("`{verb}` is not known to `workload`")),
    })
}

fn adds(mut words: Words) -> Result<WorkloadAction, String> {
    let mut scope = Vec::new();
    while let Some(one) = words.value("--scope")? {
        scope.push(one);
    }
    let file = words.value("--file")?.map(PathBuf::from);
    let lasts = words.value("--expires-in")?;
    let lasts = lasts.as_deref().unwrap_or(LASTS).parse();
    let cert_out = words.value("--cert-out")?.map(PathBuf::from);
    let replace = words.value("--replace")?;
    let principal = match words.value("--principal")?.as_deref() {
        None => None,
        Some("human") => Some(Principal::Human),
        Some("automation") => Some(Principal::Automation),
        Some(_) => return Err("`--principal` is `human` or `automation`".to_owned()),
    };
    let cert_stdout = words.is("--cert-stdout");
    words.end()?;
    if cert_stdout && cert_out.is_some() {
        return Err("the certificate goes to `--cert-out` or `--cert-stdout`".to_owned());
    }
    Ok(WorkloadAction::AddKey {
        file,
        scope,
        expires_in: lasts.map_err(|why| format!("`--expires-in`: {why}"))?,
        cert_out,
        cert_stdout,
        replace,
        principal,
    })
}

//! `settle NAME`: which of two keys goes, once the entry was written, or wasn't.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use super::words::Words;
use super::{Narrator, Secrets, answers, refuses};
use crate::commands::enroll::{self, FarHost, HeldIdentity, Settlement};
use crate::commands::host::settle_renewed;
use crate::commands::json_err::{CliError, codes};
use crate::exit_codes::EXIT_FAILURE;

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    if words.is("--renewed") {
        let name = words.one("the name of a computer")?;
        return Ok(match settle_renewed(&name) {
            Ok(settlement) => says(&settlement, &[]),
            Err(why) => refuses(&why, EXIT_FAILURE),
        });
    }
    let ssh_host = words.needs("--ssh")?;
    let remote_phux = words
        .value("--remote-phux")?
        .unwrap_or_else(|| "phux".to_owned());
    let fresh = PathBuf::from(words.needs("--fresh")?);
    let held = HeldIdentity {
        certificate: words.value("--held")?.map(PathBuf::from),
        private_key: words.value("--held-key")?.map(PathBuf::from),
    };
    let (is_recorded, is_dropped) = (words.is("--recorded"), words.is("--dropped"));
    let is_quiet = words.is("--quiet");
    let name = words.one("the name of a computer")?;
    if is_recorded == is_dropped {
        return Err("`settle` needs `--recorded` or `--dropped`".to_owned());
    }
    if ssh_host.starts_with('-') {
        return Err("`--ssh` needs a computer".to_owned());
    }
    let dir = phux_config::instance::state_dir().join("remotes");
    let fresh = enroll::enrolled_pair(&dir, &name, &fresh)
        .ok_or("`--fresh` is no certificate that `enroll` wrote for it")?;
    if let Err(why) = goes(
        &name,
        &fresh.certificate,
        held.certificate.as_deref(),
        is_recorded,
    ) {
        let why = CliError::new(codes::REGISTRY, why, "nothing was taken back");
        return Ok(refuses(&why, EXIT_FAILURE));
    }
    let far = FarHost {
        ssh_host: &ssh_host,
        remote_phux: &remote_phux,
    };
    let workload = held.replacement(&dir, &name, false);
    let mut narrator = Narrator::new(&name, is_quiet);
    enroll::login(&ssh_host);
    let settlement = enroll::settle_identity(
        &far,
        Some(&fresh),
        is_recorded,
        &held,
        &workload,
        &mut |event| narrator.says(&event),
    );
    Ok(says(&settlement, &narrator.warnings))
}

/// No key goes that an entry names.
fn goes(name: &str, fresh: &Path, held: Option<&Path>, is_recorded: bool) -> Result<(), String> {
    if is_recorded {
        return enroll::is_replaced(name, held, fresh);
    }
    if enroll::names(name, fresh)? {
        return Err(format!("the entry {name} names the new certificate"));
    }
    Ok(())
}

fn says(settlement: &Settlement, warnings: &[String]) -> ExitCode {
    let answer: Value = json!({
        "previous_credential_id": settlement.previous_credential_id,
        "previous_revoked": settlement.previous_revoked,
        "warnings": warnings,
    });
    answers(&answer)
}

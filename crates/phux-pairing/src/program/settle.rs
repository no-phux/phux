//! `settle NAME`: which of two keys goes, once the entry was written, or wasn't.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use super::words::Words;
use super::{Narrator, Secrets, answers, refuses};
use crate::commands::enroll::{
    self, ClientIdentityFiles, FarHost, Going, HeldIdentity, Settlement,
};
use crate::commands::host::settle_renewed;
use crate::commands::json_err::{CliError, codes};
use crate::exit_codes::EXIT_FAILURE;

/// What [`enroll::settle_identity`] is to do.
struct Asked {
    name: String,
    /// Not known where the key came with a link.
    ssh_host: Option<String>,
    remote_phux: String,
    fresh: ClientIdentityFiles,
    held: HeldIdentity,
    is_recorded: bool,
    is_quiet: bool,
}

impl Asked {
    fn of(mut words: Words, dir: &Path) -> Result<Self, String> {
        let ssh_host = words.value("--ssh")?;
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
        if is_recorded && ssh_host.is_none() {
            return Err("`settle --recorded` needs `--ssh`".to_owned());
        }
        if ssh_host
            .as_deref()
            .is_some_and(|host| host.is_empty() || host.starts_with('-'))
        {
            return Err("`--ssh` needs a computer".to_owned());
        }
        let fresh = enroll::enrolled_pair(dir, &name, &fresh)
            .ok_or("`--fresh` is no certificate that `enroll` wrote for it")?;
        Ok(Self {
            name,
            ssh_host,
            remote_phux,
            fresh,
            held,
            is_recorded,
            is_quiet,
        })
    }

    /// No key goes that an entry names.
    fn goes(&self, dir: &Path) -> Result<(), String> {
        if !self.is_recorded {
            return Going::unrecorded(&self.fresh).is_free();
        }
        enroll::is_recorded(&self.name, &self.fresh)?;
        let workload = self.held.replacement(dir, &self.name, false);
        Going::replaced(&self.held, &self.fresh, &workload).is_free()
    }
}

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    if words.is("--renewed") {
        let name = words.one("the name of a computer")?;
        return Ok(match settle_renewed(&name) {
            Ok(settlement) => says(&settlement, &[]),
            Err(why) => refuses(&why, EXIT_FAILURE),
        });
    }
    let dir = phux_config::instance::state_dir().join("remotes");
    let asked = Asked::of(words, &dir)?;
    if let Err(why) = asked.goes(&dir) {
        let why = CliError::new(codes::REGISTRY, why, "nothing was taken back");
        return Ok(refuses(&why, EXIT_FAILURE));
    }
    let Some(ssh_host) = &asked.ssh_host else {
        return Ok(forgets(&asked.fresh));
    };
    let far = FarHost {
        ssh_host,
        remote_phux: &asked.remote_phux,
    };
    let workload = asked.held.replacement(&dir, &asked.name, false);
    let mut narrator = Narrator::new(&asked.name, asked.is_quiet);
    enroll::login(ssh_host);
    let settlement = enroll::settle_identity(
        &far,
        Some(&asked.fresh),
        asked.is_recorded,
        &asked.held,
        &workload,
        &mut |event| narrator.says(&event),
    );
    Ok(says(&settlement, &narrator.warnings))
}

/// Without a way there only the files go.
fn forgets(fresh: &ClientIdentityFiles) -> ExitCode {
    fresh.discard_if_fresh();
    let id = fresh.credential_id.as_deref().unwrap_or("ID");
    let warning = format!(
        "the new key is gone here and still valid on the other computer; take it back there with `phux workload revoke {id}`"
    );
    says(&Settlement::default(), &[warning])
}

fn says(settlement: &Settlement, warnings: &[String]) -> ExitCode {
    let answer: Value = json!({
        "previous_credential_id": settlement.previous_credential_id,
        "previous_revoked": settlement.previous_revoked,
        "warnings": warnings,
    });
    answers(&answer)
}

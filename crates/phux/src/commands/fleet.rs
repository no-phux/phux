//! Offline federation. Reporting and dispatch use separate policies and signature domains.
mod assignment;
mod keys;
mod ledger;
mod local;
mod origin;
mod reduce;
#[cfg(test)]
mod tests;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};

use super::cli::{FleetArgs, FleetCommand};

const SCHEMA: &str = "phux.fleet/v1";

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Counts {
    working: u64,
    blocked: u64,
    idle: u64,
    done: u64,
    unknown: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    schema: String,
    source: String,
    round: String,
    oldest_unix: u64,
    newest_unix: u64,
    leaves: u64,
    partial: bool,
    counts: Counts,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    report: Report,
    signature: String,
}

fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| "invalid system clock".into())
}

fn check_name(name: &str) -> Result<(), String> {
    let valid = |c: u8| c.is_ascii_alphanumeric() || b"._-".contains(&c);
    if !(1..=80).contains(&name.len()) || !name.bytes().all(valid) {
        return Err("expected a short ASCII source name".into());
    }
    Ok(())
}

fn check_round(round: &str) -> Result<(), String> {
    if round.len() != 32 || !round.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("use a fresh 32-digit hexadecimal round ID".into());
    }
    Ok(())
}

impl Report {
    fn payload(&self) -> Result<Vec<u8>, String> {
        let mut bytes = b"phux.fleet/v1\0".to_vec();
        serde_json::to_writer(&mut bytes, self).map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    fn sign(self, key: &SigningKey) -> Result<Signed, String> {
        let signature = hex::encode(key.sign(&self.payload()?).to_bytes());
        Ok(Signed {
            report: self,
            signature,
        })
    }
}

fn emit(value: &impl Serialize, partial: bool) -> Result<ExitCode, String> {
    let line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    outln!("{line}");
    Ok(ExitCode::from(u8::from(partial)))
}

fn report_local(
    key: &std::path::Path,
    source: &str,
    round: &str,
    socket: Option<PathBuf>,
) -> Result<ExitCode, String> {
    check_name(source)?;
    check_round(round)?;
    let signer = keys::load(key)?;
    let oldest_unix = now()?;
    let (counts, partial) = local::collect(socket)?;
    let report = Report {
        schema: SCHEMA.into(),
        source: source.into(),
        round: round.into(),
        oldest_unix,
        newest_unix: now()?,
        leaves: 1,
        partial,
        counts,
    };
    emit(&report.sign(&signer)?, partial)
}

fn execute(command: &FleetCommand, socket: Option<PathBuf>) -> Result<ExitCode, String> {
    match command {
        FleetCommand::Keygen { key } => {
            let public = keys::generate(key)?;
            emit(&serde_json::json!({"public_key":public}), false)
        }
        FleetCommand::Report { key, source, round } => report_local(key, source, round, socket),
        FleetCommand::Assign {
            key,
            issuer,
            target,
            profile,
            operation,
            expires_at,
        } => assignment::issue(key, issuer, target, profile, operation, *expires_at),
        FleetCommand::Apply { policy, ledger } => {
            assignment::receive(policy, ledger, socket, assignment::Mode::Apply)
        }
        FleetCommand::Recover { policy, ledger } => {
            assignment::receive(policy, ledger, socket, assignment::Mode::Recover)
        }
        FleetCommand::Combine {
            key,
            source,
            round,
            policy,
        } => {
            check_name(source)?;
            let signer = keys::load(key)?;
            let aggregate =
                reduce::read(policy, round, io::stdin().lock(), Some((source, &signer)))?;
            let report = aggregate.report(source);
            let partial = report.partial;
            emit(&report.sign(&signer)?, partial)
        }
        FleetCommand::Verify { policy, round } => {
            let aggregate = reduce::read(policy, round, io::stdin().lock(), None)?;
            emit(&aggregate, aggregate.partial)
        }
    }
}

pub(crate) fn run(args: &FleetArgs, socket: Option<PathBuf>) -> ExitCode {
    execute(&args.command, socket).unwrap_or_else(|reason| {
        error!("fleet: {reason}");
        ExitCode::from(2)
    })
}

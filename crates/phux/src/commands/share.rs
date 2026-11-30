//! `phux share` — folder-scoped share grants.
//!
//! `grant` enrolls one share credential (or mints a ticket that will),
//! `grants` lists them, and `revoke` retires one. They write the workload
//! registry directly, the same store as `phux workload`, and never a terminal
//! scope. A share grant expires; the default is one hour and the longest is
//! twelve. `--no-expiry` is refused.

use std::path::PathBuf;
use std::process::ExitCode;

use jiff::Timestamp;
use phux_protocol::share::{ShareAccess, ShareGrammarError, ShareScope};
use phux_server::workload::{self, WorkloadError, WorkloadPaths, WorkloadRegistry, tickets};
use serde_json::json;
use usage::{Subcommands, ValueEnum};

use super::json_err::{CliError, codes};
use super::workload::{
    Report, ShareIssuedTo, check_cert_out, cli_error, read_material, timestamp, write_issued,
};

/// `ro` or `rw` on `phux share grant --access`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ShareAccessFlag {
    /// Read the prefix.
    Ro,
    /// Read and write the prefix.
    Rw,
}

impl From<ShareAccessFlag> for ShareAccess {
    fn from(access: ShareAccessFlag) -> Self {
        match access {
            ShareAccessFlag::Ro => Self::Read,
            ShareAccessFlag::Rw => Self::ReadWrite,
        }
    }
}

#[derive(Debug, Subcommands)]
pub(crate) enum ShareAction {
    /// Mint a folder-scoped share grant
    ///
    /// NAME is the share folder (1 to 64 of a-z, 0-9, and '-'). An optional
    /// /prefix is a relative path inside it. The grant is a share credential,
    /// not a terminal scope and not a satellite. It expires: the default is
    /// 1h and the longest is 12h. `--no-expiry` is refused. Without
    /// `--ticket`, a certificate or CSR is read the same way as `phux
    /// workload add-key`. `--ticket` prints a single-use enrollment secret
    /// instead of reading a key.
    Grant {
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
        /// `ro` or `rw`.
        #[usage(long, value_enum)]
        access: ShareAccessFlag,
        /// Lifetime. `Nh`, `Nm`, `Ns`, or a number of seconds. Omitted, the
        /// grant lasts [`DEFAULT_SHARE_TTL_SECONDS`](phux_server::workload::DEFAULT_SHARE_TTL_SECONDS).
        /// The maximum is 12h.
        #[usage(long, value_name = "DURATION")]
        ttl: Option<String>,
        /// Refused. A share grant always expires.
        #[usage(long)]
        no_expiry: bool,
        /// Print a single-use enrollment ticket instead of reading a key.
        #[usage(long, conflicts("--file", "--cert-out", "--cert-stdout"))]
        ticket: bool,
        /// Read the certificate or CSR from this file instead of stdin.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// New file to write the certificate issued for a CSR to.
        #[usage(long, value_name = "PATH", conflicts("--cert-stdout"))]
        cert_out: Option<PathBuf>,
        /// Print the certificate chain issued for a CSR on stdout.
        #[usage(long)]
        cert_stdout: bool,
    },
    /// List share grants
    Grants,
    /// Copy files from a share onto this machine.
    ///
    /// Every name is checked with [`SharePath::parse`](phux_protocol::share::SharePath::parse)
    /// before it is placed under DEST. The folder store is not in this build,
    /// so an authorized copy returns `not_yet_available` (S04).
    Pull {
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
        /// Directory to write into.
        dest: PathBuf,
    },
    /// Copy files from this machine onto a share.
    ///
    /// A stale revision writes a conflict copy beside the file. The folder
    /// store is not in this build, so the transfer returns `not_yet_available`
    /// (S04) and does not pretend the push landed.
    Push {
        /// Local file or directory.
        source: PathBuf,
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
    },
    /// Revoke a share grant
    ///
    /// Refuses a terminal or satellite credential; those stay on `phux
    /// workload revoke`. A `t-...` id withdraws an unspent share ticket.
    Revoke {
        /// `sha256:...` from `phux share grants`, or an unspent share ticket.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
    },
}

/// `phux share ...`.
pub(crate) fn run(action: ShareAction, json: bool) -> ExitCode {
    let paths = WorkloadPaths::from_env();
    let outcome = match action {
        ShareAction::Grant {
            target,
            access,
            ttl,
            no_expiry,
            ticket,
            file,
            cert_out,
            cert_stdout,
        } => {
            let issued = match cert_out {
                Some(path) => ShareIssuedTo::File(path),
                None if cert_stdout => ShareIssuedTo::Stdout,
                None => ShareIssuedTo::Nowhere,
            };
            grant(&GrantRequest {
                paths: &paths,
                target: &target,
                access: access.into(),
                ttl: ttl.as_deref(),
                no_expiry,
                ticket,
                file: file.as_deref(),
                issued: &issued,
            })
        }
        ShareAction::Grants => grants(&paths),
        ShareAction::Pull { target, dest } => remote_copy(&target, &dest, false),
        ShareAction::Push { source, target } => remote_copy(&target, &source, true),
        ShareAction::Revoke { credential_id } => revoke(&paths, &credential_id),
    };
    match outcome {
        Ok(report) => report.print(json),
        Err(error) => super::json_err::emit(json, &error, 1),
    }
}

struct GrantRequest<'a> {
    paths: &'a WorkloadPaths,
    target: &'a str,
    access: ShareAccess,
    ttl: Option<&'a str>,
    no_expiry: bool,
    ticket: bool,
    file: Option<&'a std::path::Path>,
    issued: &'a ShareIssuedTo,
}

fn grant(request: &GrantRequest<'_>) -> Result<Report, CliError> {
    let GrantRequest {
        paths,
        target,
        access,
        ttl,
        no_expiry,
        ticket,
        file,
        issued,
    } = request;
    if *no_expiry {
        return Err(CliError::new(
            codes::USAGE_ERROR,
            "a share grant cannot use --no-expiry",
            "pass --ttl, up to 12h; a grant with no expiry is not a share grant",
        ));
    }
    let ttl_seconds = match ttl {
        None => workload::DEFAULT_SHARE_TTL_SECONDS,
        Some(text) => parse_ttl(text)?,
    };
    let scope = ShareScope::from_target(*access, target).map_err(grammar_error)?;
    let grants = vec![scope.to_string()];
    let expires_at = Timestamp::now().as_second().saturating_add(ttl_seconds);
    if *ticket {
        return mint_ticket(paths, &grants, ttl_seconds);
    }
    let material = read_material(*file)?;
    check_cert_out(&material, issued)?;
    let prepared = workload::prepare_enrollment(paths, &material, expires_at)
        .map_err(|error| cli_error(&error))?;
    let written = write_issued(&prepared, issued.file())?;
    let registered = prepared
        .commit_share(&paths.registry, &grants, expires_at)
        .map_err(|error| {
            if let Some(path) = &written {
                let _ = std::fs::remove_file(path);
            }
            cli_error(&error)
        })?;
    let mut prose = vec![
        format!("Enrolled share grant {}", registered.id),
        format!("  share:       {}", grants.join(" ")),
        format!("  expires:     {}", timestamp(expires_at)),
        format!("  generation:  {}", registered.generation),
    ];
    if written.is_some() {
        prose.push("  certificate: written to the --cert-out file".to_owned());
    }
    let payload = matches!(issued, ShareIssuedTo::Stdout)
        .then(|| prepared.issued_chain_pem().map(str::to_owned))
        .flatten();
    let mut document = json!({
        "schema_version": 1,
        "operation": "share-grant",
        "credential_id": registered.id,
        "share": grants,
        "expires_at": expires_at,
        "registry_generation": registered.generation,
        "certificate_written": written.is_some(),
    });
    if let Some(chain) = &payload {
        document["certificate_chain"] = json!(chain);
    }
    Ok(Report {
        document,
        prose,
        payload,
    })
}

fn mint_ticket(
    paths: &WorkloadPaths,
    grants: &[String],
    ttl_seconds: i64,
) -> Result<Report, CliError> {
    let minted = tickets::mint_share_ticket(
        &tickets::tickets_path(&paths.registry),
        grants.to_vec(),
        ttl_seconds,
        tickets::DEFAULT_TICKET_SECONDS,
    )
    .map_err(|error| cli_error(&error))?;
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "share-ticket",
            "ticket_id": minted.id,
            "secret": minted.secret_hex,
            "share": grants,
            "credential_seconds": ttl_seconds,
            "ticket_expires_at": minted.expires_at,
        }),
        prose: vec![
            format!("Share ticket {}", minted.id),
            format!("  share:    {}", grants.join(" ")),
            format!("  secret:   {}", minted.secret_hex),
            format!("  ticket expires: {}", timestamp(minted.expires_at)),
            "The secret is shown once. Redeeming it enrolls this share grant and nothing else."
                .to_owned(),
        ],
        payload: None,
    })
}

fn grants(paths: &WorkloadPaths) -> Result<Report, CliError> {
    let registry = WorkloadRegistry::load(&paths.registry).map_err(|error| cli_error(&error))?;
    let now = Timestamp::now().as_second();
    let shares: Vec<_> = registry
        .credentials()
        .iter()
        .filter(|credential| matches!(credential.kind(), workload::CredentialKind::Share { .. }))
        .collect();
    let mut prose = vec![format!(
        "registry generation {}, {} share grant(s)",
        registry.generation(),
        shares.len()
    )];
    let mut documents = Vec::new();
    for credential in shares {
        let grant_text: Vec<String> = credential
            .share_scopes()
            .iter()
            .map(ToString::to_string)
            .collect();
        let status = if credential.revoked_at.is_some() {
            "revoked"
        } else if credential.is_active_at(now) {
            "active"
        } else {
            "expired"
        };
        prose.push(format!("{}  {status}", credential.id));
        prose.push(format!("  share:   {}", grant_text.join(" ")));
        prose.push(format!(
            "  expires: {}",
            credential
                .expires_at
                .map_or_else(|| "never".to_owned(), timestamp)
        ));
        documents.push(json!({
            "credential_id": credential.id,
            "status": status,
            "share": grant_text,
            "expires_at": credential.expires_at,
            "revoked_at": credential.revoked_at,
        }));
    }
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "share-grants",
            "registry_generation": registry.generation(),
            "grants": documents,
        }),
        prose,
        payload: None,
    })
}

fn revoke(paths: &WorkloadPaths, id: &str) -> Result<Report, CliError> {
    if tickets::is_ticket_id(id) {
        return revoke_ticket(paths, id);
    }
    if !workload::is_canonical_credential_id(id) {
        return Err(cli_error(&WorkloadError::InvalidCredentialId));
    }
    let registry = WorkloadRegistry::load(&paths.registry).map_err(|error| cli_error(&error))?;
    let credential = registry
        .credentials()
        .iter()
        .find(|credential| credential.id == id)
        .ok_or_else(|| cli_error(&WorkloadError::NotFound(id.to_owned())))?;
    if !matches!(credential.kind(), workload::CredentialKind::Share { .. }) {
        return Err(CliError::new(
            codes::WORKLOAD,
            "phux share revoke only retires a share grant",
            "a terminal or satellite credential is revoked with `phux workload revoke`",
        ));
    }
    let revocation =
        WorkloadRegistry::revoke(&paths.registry, id).map_err(|error| cli_error(&error))?;
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "share-revoke",
            "credential_id": id,
            "revoked_at": revocation.revoked_at,
            "newly_revoked": revocation.newly_revoked,
            "registry_generation": revocation.generation,
        }),
        prose: vec![format!(
            "Revoked share grant {id} (registry generation {}).",
            revocation.generation
        )],
        payload: None,
    })
}

fn revoke_ticket(paths: &WorkloadPaths, id: &str) -> Result<Report, CliError> {
    let path = tickets::tickets_path(&paths.registry);
    let revoked = tickets::revoke_ticket(&path, id).map_err(|error| cli_error(&error))?;
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "share-revoke-ticket",
            "ticket_id": id,
            "revoked": revoked,
        }),
        prose: vec![if revoked {
            format!("Withdrew share ticket {id}.")
        } else {
            format!("Share ticket {id} was already spent, expired, or withdrawn.")
        }],
        payload: None,
    })
}

/// `1h`, `30m`, `90s`, or a bare number of seconds, in `1..=12h`.
pub(crate) fn parse_ttl(text: &str) -> Result<i64, CliError> {
    let (number, unit) = match text.as_bytes().last().copied() {
        Some(b'h') => (&text[..text.len() - 1], 3600),
        Some(b'm') => (&text[..text.len() - 1], 60),
        Some(b's') => (&text[..text.len() - 1], 1),
        _ => (text, 1),
    };
    let malformed = || {
        CliError::new(
            codes::USAGE_ERROR,
            "a share grant TTL is Nh, Nm, Ns, or a number of seconds",
            "for example --ttl 1h, at most 12h",
        )
    };
    if number.is_empty()
        || !number.bytes().all(|byte| byte.is_ascii_digit())
        || (number.len() > 1 && number.starts_with('0'))
    {
        return Err(malformed());
    }
    let count: i64 = number.parse().map_err(|_| malformed())?;
    let seconds = count.checked_mul(unit).ok_or_else(malformed)?;
    if (1..=workload::MAX_SHARE_TTL_SECONDS).contains(&seconds) {
        Ok(seconds)
    } else {
        Err(CliError::new(
            codes::USAGE_ERROR,
            "a share grant TTL must be between 1 second and 12 hours",
            "pass --ttl 1h, or up to 12h; --no-expiry is refused",
        ))
    }
}

/// Check the share target, then refuse to invent a transfer.
fn remote_copy(target: &str, _local: &std::path::Path, push: bool) -> Result<Report, CliError> {
    let scope = ShareScope::from_target(ShareAccess::Read, target).map_err(grammar_error)?;
    if !scope.prefix.as_str().is_empty() {
        phux_protocol::share::SharePath::parse(scope.prefix.as_str()).map_err(grammar_error)?;
    }
    Err(CliError::new(
        codes::USAGE_ERROR,
        "not_yet_available",
        format!(
            "{} waits for the share store (S04). Grant {} was checked and nothing was written.",
            if push { "push" } else { "pull" },
            scope
        ),
    ))
}

fn grammar_error(error: ShareGrammarError) -> CliError {
    CliError::new(
        codes::USAGE_ERROR,
        error.to_string(),
        "pass NAME or NAME/prefix: the name is 1 to 64 of a-z, 0-9, and '-', and the prefix stays inside that folder",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_accepts_the_default_and_refuses_the_edges() {
        assert_eq!(
            parse_ttl("1h").unwrap(),
            phux_server::workload::DEFAULT_SHARE_TTL_SECONDS
        );
        assert_eq!(parse_ttl("12h").unwrap(), 12 * 3600);
        assert_eq!(parse_ttl("30m").unwrap(), 1800);
        assert_eq!(parse_ttl("90s").unwrap(), 90);
        assert_eq!(parse_ttl("1").unwrap(), 1);
        assert!(parse_ttl("13h").is_err());
        assert!(parse_ttl("0s").is_err());
        assert!(parse_ttl("01h").is_err());
        assert!(parse_ttl("1h30m").is_err());
        assert!(parse_ttl("").is_err());
    }
}

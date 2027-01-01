//! The authority and registry verbs of `phux workload`: `authority
//! [--init|--rotate]`, `list`, `repair-paired`, `grant`, `ungrant`,
//! `revoke`, and `sync-managed`.

use std::io::Read;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use phux_protocol::kinds::Verb;
use phux_protocol::scope::{ScopeGrant, Selector};
use phux_protocol::wire::frame::ControlClass;
use phux_server::workload::{self, WorkloadCredential, WorkloadPaths, WorkloadRegistry};
use serde_json::json;

use super::{Report, cli_error, timestamp};
use crate::commands::json_err::{CliError, codes};

pub(super) fn authority(paths: &WorkloadPaths, init: bool) -> Result<Report, CliError> {
    let status = if init {
        workload::init_authority(&paths.ca_cert, &paths.ca_key)
    } else {
        workload::ca_fingerprint(&paths.ca_cert).map(|fingerprint| workload::AuthorityStatus {
            fingerprint,
            created: false,
        })
    }
    .map_err(|error| cli_error(&error))?;
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "ca_fingerprint": status.fingerprint,
            "created": status.created,
        }),
        prose: vec![status.fingerprint],
        payload: None,
    })
}

/// `phux workload authority --rotate`.
pub(super) fn rotate(paths: &WorkloadPaths) -> Result<Report, CliError> {
    let (cert, key) = server_pair_paths();
    let server = cert
        .as_deref()
        .zip(key.as_deref())
        .map(|(cert, key)| workload::ServerPair { cert, key });
    let rotation = workload::rotate_authority(paths, server).map_err(|error| cli_error(&error))?;
    let mut prose = vec![
        "Rotated the workload certificate authority.".to_owned(),
        format!("  previous  {}", rotation.previous),
        format!("  new       {}", rotation.fingerprint),
    ];
    match &rotation.server_leaf {
        Some(leaf) => prose.push(format!("  server certificate re-issued under it: {leaf}")),
        None if cert.is_none() => prose.push(
            "  server certificate left alone: PHUX_WS_TLS_CERT/PHUX_WS_TLS_KEY name an operator-supplied one"
                .to_owned(),
        ),
        None => prose.push(
            "  no server certificate yet; the first remote listener is issued one under the new authority"
                .to_owned(),
        ),
    }
    prose.extend([
        format!(
            "The replaced files are kept beside the new ones with the suffix .{}.",
            rotation.retired_suffix
        ),
        "Next:".to_owned(),
        "  1. Restart the server to present it: `phux upgrade` (sessions survive).".to_owned(),
        "  2. Re-pair every client. Each refuses this server, naming both fingerprints, until it does:"
            .to_owned(),
        "       `phux host add NAME` on each machine that added this host over ssh (it re-enrolls too)"
            .to_owned(),
        "       `phux pair --qr` here, scanned by each phone".to_owned(),
        "     Workload credentials the old authority issued no longer verify; `phux host add` re-enrolls them."
            .to_owned(),
    ]);
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "rotated": true,
            "ca_fingerprint": rotation.fingerprint,
            "previous_ca_fingerprint": rotation.previous,
            "server_cert_fingerprint": rotation.server_leaf,
            "retired_suffix": rotation.retired_suffix,
        }),
        prose,
        payload: None,
    })
}

/// The server's own TLS pair, as the server resolves it: `None` for both when
/// `PHUX_WS_TLS_CERT` or `PHUX_WS_TLS_KEY` names an operator-supplied one,
/// which rotation never touches.
fn server_pair_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    if std::env::var_os("PHUX_WS_TLS_CERT").is_some()
        || std::env::var_os("PHUX_WS_TLS_KEY").is_some()
    {
        return (None, None);
    }
    (
        Some(phux_server::transport::tls::default_cert_path()),
        Some(phux_server::transport::tls::default_key_path()),
    )
}

pub(super) fn list(paths: &WorkloadPaths, public_keys: bool) -> Result<Report, CliError> {
    let registry = WorkloadRegistry::load(&paths.registry).map_err(|error| cli_error(&error))?;
    let now = Timestamp::now().as_second();
    let credentials = registry.credentials();
    let mut prose = vec![format!(
        "registry generation {}, {} credential(s)",
        registry.generation(),
        credentials.len()
    )];
    for credential in credentials {
        prose.extend(credential_lines(credential, now, public_keys));
    }
    let documents: Vec<serde_json::Value> = credentials
        .iter()
        .map(|credential| credential_document(credential, now, public_keys))
        .collect();
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "registry_instance": registry.instance_id(),
            "registry_generation": registry.generation(),
            "credentials": documents,
        }),
        prose,
        payload: None,
    })
}

fn status(credential: &WorkloadCredential, now: i64) -> &'static str {
    if credential.revoked_at.is_some() {
        "revoked"
    } else if credential.is_active_at(now) {
        "active"
    } else {
        "expired"
    }
}

fn credential_lines(credential: &WorkloadCredential, now: i64, public_keys: bool) -> Vec<String> {
    let expires = credential
        .expires_at
        .map_or_else(|| "never".to_owned(), timestamp);
    let mut lines = vec![
        format!("{}  {}", credential.id, status(credential, now)),
        credential.satellite().map_or_else(
            || {
                if credential.share_scopes().is_empty() {
                    format!("  scopes:  {}", credential.scopes().join(" "))
                } else {
                    let grants: Vec<String> = credential
                        .share_scopes()
                        .iter()
                        .map(ToString::to_string)
                        .collect();
                    format!("  share:   {} (no terminal scope)", grants.join(" "))
                }
            },
            |name| format!("  satellite: {name} (no terminal scope)"),
        ),
        format!("  principal: {}", credential.enrolled_for().as_str()),
        format!("  expires: {expires}"),
    ];
    if let Some(subject) = &credential.subject {
        lines.push(format!("  subject: {subject}"));
    }
    if let Some(org) = &credential.managed {
        lines.push(format!("  managed by: {org}"));
    }
    if let Some(revoked_at) = credential.revoked_at {
        lines.push(format!("  revoked: {}", timestamp(revoked_at)));
    }
    if public_keys {
        lines.push(format!(
            "  public key: {}",
            hex::encode(&credential.public_key)
        ));
    }
    lines
}

fn credential_document(
    credential: &WorkloadCredential,
    now: i64,
    public_keys: bool,
) -> serde_json::Value {
    let mut document = json!({
        "credential_id": credential.id,
        "status": status(credential, now),
        "scopes": credential.scopes(),
        "principal": credential.enrolled_for().as_str(),
        "expires_at": credential.expires_at,
        "revoked_at": credential.revoked_at,
        "subject": credential.subject,
        "managed": credential.managed,
    });
    if public_keys {
        document["public_key"] = json!(hex::encode(&credential.public_key));
    }
    if let Some(name) = credential.satellite() {
        document["satellite"] = json!(name);
    }
    if !credential.share_scopes().is_empty() {
        document["share"] = json!(
            credential
                .share_scopes()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        );
    }
    document
}

pub(super) fn repair_paired(
    paths: &WorkloadPaths,
    credential_id: &str,
) -> Result<Report, CliError> {
    let outcome = WorkloadRegistry::repair_paired_device(&paths.registry, credential_id)
        .map_err(|error| cli_error(&error))?;
    let status = if outcome.updated {
        "Repaired"
    } else {
        "Already repaired"
    };
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "credential_id": credential_id,
            "registry_generation": outcome.generation,
            "updated": outcome.updated,
            "scopes": [workload::PAIRED_DEVICE_SCOPE],
        }),
        prose: vec![
            format!("{status}: {credential_id} (registry generation {}).", outcome.generation),
            "Reconnect the device to use full control. Its key and expiry are unchanged; no re-pair or server restart is needed.".to_owned(),
        ],
        payload: None,
    })
}

/// `phux workload grant|ungrant`: add or remove one scope, and say what the
/// grant lets the device do.
pub(super) fn change_scope(
    paths: &WorkloadPaths,
    credential_id: &str,
    scope: &str,
    add: bool,
) -> Result<Report, CliError> {
    let change = WorkloadRegistry::change_scope(&paths.registry, credential_id, scope, add)
        .map_err(|error| cli_error(&error))?;
    // `change_scope` refused a scope that does not parse.
    let meaning = ScopeGrant::parse(scope).map_or_default(|grant| grant_meaning(&grant));
    let (done, unchanged) = if add {
        ("Granted", "already holds")
    } else {
        ("Removed", "does not hold")
    };
    let mut prose = vec![if change.updated {
        format!(
            "{done} {scope} for {credential_id} (registry generation {}).",
            change.generation
        )
    } else {
        format!("{credential_id} {unchanged} {scope}; nothing changed.")
    }];
    prose.push(format!(
        "  {}{meaning}",
        if add { "" } else { "no longer " }
    ));
    prose.push(format!("  scopes now: {}", change.scopes.join(" ")));
    if change.updated {
        prose.push(if add {
            "The device gets it at its next connection; no re-pair or server restart is needed."
                .to_owned()
        } else {
            "A running server ends the device's connections that relied on it; it reconnects with what remains."
                .to_owned()
        });
    }
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": if add { "grant" } else { "ungrant" },
            "credential_id": credential_id,
            "scope": scope,
            "meaning": meaning,
            "updated": change.updated,
            "scopes": change.scopes,
            "registry_generation": change.generation,
        }),
        prose,
        payload: None,
    })
}

/// One sentence saying what `grant` lets a device do.
fn grant_meaning(grant: &ScopeGrant) -> String {
    let verbs: Vec<&str> = grant
        .verbs
        .iter()
        .map(phux_protocol::scope::verb_name)
        .collect();
    let control = grant.verbs.contains(Verb::Input);
    let watch = grant.verbs.contains(Verb::Observe);
    let opens = grant.verbs.contains(Verb::Create);
    let reach = match &grant.selector {
        Selector::Control(class, host) => {
            let place = host.as_ref().map_or_else(
                || "this machine".to_owned(),
                |h| format!("satellite {}", h.as_str()),
            );
            let what = match class {
                ControlClass::Page => "every browser page",
                ControlClass::Window => "every mirrored application window",
                ControlClass::Display => {
                    "every mirrored display (a display shows every application on that screen)"
                }
            };
            let and = match (watch, control) {
                (true, true) => "; it can watch them and click, type, scroll and navigate there",
                (false, true) => "; it can click, type, scroll and navigate there",
                (true, false) if *class == ControlClass::Page => {
                    "; a page is also watched through its terminal"
                }
                (true, false) => "; it can watch them, and controls nothing without input",
                (false, false) => "; without observe or input it reaches nothing there",
            };
            let relay = if host.is_some() {
                " (the satellite must also grant this hub's credential the same class)"
            } else {
                ""
            };
            // Whoever types in a page chooses where it goes.
            let network = if *class == ControlClass::Page && (control || opens) {
                "; a page reaches what that machine reaches, also its own localhost and the \
                 router and other devices of its network"
            } else {
                ""
            };
            format!("{what} on {place}{and}{network}{relay}")
        }
        Selector::Resource(key) => format!(
            "the one resource {key}{}",
            match (watch, control) {
                (_, true) =>
                    ", and watch or control it if it is a page, window or display; a page reaches \
                     what this machine reaches, also its own localhost and network",
                (true, false) => ", and watch it if it is a mirrored window or display",
                (false, false) => "",
            }
        ),
        other => format!(
            "{} ({other}); no window or display, and no input to any mirror: those need a class grant",
            match other {
                Selector::Global => "every session, terminal and satellite",
                Selector::HostLocal => "every session and terminal on this machine",
                Selector::HostSatellite(_) => "every terminal on that satellite",
                Selector::Session(_) => "that session and its terminals",
                _ => "those terminals",
            }
        ),
    };
    format!("lets the device {} on {reach}", verbs.join("+"))
}

pub(super) fn revoke(paths: &WorkloadPaths, credential_id: &str) -> Result<Report, CliError> {
    if workload::tickets::is_ticket_id(credential_id) {
        return revoke_ticket(paths, credential_id);
    }
    let outcome = WorkloadRegistry::revoke(&paths.registry, credential_id)
        .map_err(|error| cli_error(&error))?;
    let prose = if outcome.newly_revoked {
        vec![
            format!(
                "Revoked {credential_id} (registry generation {}).",
                outcome.generation
            ),
            "A running server refuses it from its next connection attempt and ends its live connections; no restart is needed."
                .to_owned(),
        ]
    } else {
        vec![format!(
            "{credential_id} was already revoked at {}.",
            timestamp(outcome.revoked_at)
        )]
    };
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "revoke",
            "credential_id": credential_id,
            "revoked_at": outcome.revoked_at,
            "newly_revoked": outcome.newly_revoked,
            "registry_generation": outcome.generation,
        }),
        prose,
        payload: None,
    })
}

/// Withdraw an unspent enrollment ticket (`t-…`): it is refused from now on,
/// like a consumed one.
fn revoke_ticket(paths: &WorkloadPaths, ticket_id: &str) -> Result<Report, CliError> {
    let registry = &paths.registry;
    let path = workload::tickets::tickets_path(registry);
    let newly_revoked = match workload::tickets::revoke_ticket(&path, ticket_id) {
        Err(workload::WorkloadError::NotFound(_)) => {
            workload::tickets::end_guest(registry, &crate::commands::pair::tokens_path(), ticket_id)
        }
        revoked => revoked,
    }
    .map_err(|error| cli_error(&error))?;
    let prose = vec![if newly_revoked {
        format!("Revoked enrollment ticket {ticket_id}; nothing can enroll with it now.")
    } else {
        format!("Enrollment ticket {ticket_id} was already used, expired, or revoked.")
    }];
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "revoke_ticket",
            "ticket_id": ticket_id,
            "newly_revoked": newly_revoked,
        }),
        prose,
        payload: None,
    })
}

/// Largest `sync-managed` document read: the registry's own file bound.
const MAX_MANAGED_DOCUMENT: u64 = 4 * 1024 * 1024;

/// `phux workload sync-managed`: replace organization `org`'s credentials
/// with the document in `file` (stdin for `-` or none).
pub(super) fn sync_managed(
    paths: &WorkloadPaths,
    org: &str,
    file: Option<&Path>,
) -> Result<Report, CliError> {
    let mut document = Vec::new();
    let read = match file.filter(|path| *path != Path::new("-")) {
        // The path is not echoed, as for `add-key --file`.
        Some(path) => std::fs::File::open(path)
            .and_then(|file| file.take(MAX_MANAGED_DOCUMENT).read_to_end(&mut document)),
        None => std::io::stdin()
            .lock()
            .take(MAX_MANAGED_DOCUMENT)
            .read_to_end(&mut document),
    };
    read.map_err(|error| {
        CliError::new(
            codes::WORKLOAD,
            format!("cannot read the managed credentials document: {error}"),
            "",
        )
    })?;
    let outcome = WorkloadRegistry::sync_managed(&paths.registry, org, &document)
        .map_err(|error| cli_error(&error))?;
    Ok(Report {
        document: json!({
            "schema_version": 1,
            "operation": "sync-managed",
            "org": org,
            "added": outcome.added,
            "updated": outcome.updated,
            "removed": outcome.removed,
            "unchanged": outcome.unchanged,
            "registry_generation": outcome.generation,
            "restart_required": false,
        }),
        prose: vec![format!(
            "{org}: {} added, {} updated, {} removed, {} unchanged (registry generation {}).",
            outcome.added, outcome.updated, outcome.removed, outcome.unchanged, outcome.generation
        )],
        payload: None,
    })
}

#[cfg(test)]
mod tests {
    use super::{ScopeGrant, grant_meaning};

    #[test]
    fn a_grant_of_pages_says_that_they_reach_the_network() {
        let means = |scope: &str| ScopeGrant::parse(scope).map(|grant| grant_meaning(&grant));
        for scope in ["input@page", "create@page"] {
            assert!(means(scope).is_ok_and(|means| means.contains("its own localhost")));
        }
        for scope in ["observe@page", "input@window"] {
            assert!(means(scope).is_ok_and(|means| !means.contains("localhost")));
        }
    }
}

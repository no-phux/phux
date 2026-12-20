//! macOS only: which program the live server runs from, against the
//! `phux Server` bundle, and the privacy grants it holds (`PRIVACY_STATUS`).

use std::path::Path;

use phux_client::org::OrgError;
use phux_config::server_bundle;

use super::Check;
use crate::commands::cli_runtime;

/// The `server-bundle` and `permissions` checks; none off macOS, and none
/// when the server is unreachable (the `server` check says so).
pub(super) fn check_permissions(socket_path: &Path) -> Vec<Check> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let Ok(rt) = cli_runtime() else {
        return Vec::new();
    };
    match rt.block_on(phux_client::privacy::privacy_status(socket_path)) {
        Ok(report) => {
            let bundle = server_bundle::root()
                .filter(|root| server_bundle::current_executable(root).is_file());
            vec![
                bundle_check(&report, bundle.as_deref()),
                permissions_check(&report),
            ]
        }
        Err(OrgError::Unsupported) => vec![Check::warn(
            "permissions",
            "the running server predates PRIVACY_STATUS",
            "`phux upgrade` hands it to the installed binary without losing sessions",
        )],
        Err(_) => Vec::new(),
    }
}

/// Whether the live server runs from the bundle's `Current` path, where
/// grants given to `phux Server` reach it.
fn bundle_check(report: &serde_json::Value, bundle: Option<&Path>) -> Check {
    let exe = report["executable"].as_str().unwrap_or("an unknown path");
    let Some(root) = bundle else {
        return Check::pass(
            "server-bundle",
            format!("server runs from {exe}; no phux Server.app is installed"),
        );
    };
    let current = server_bundle::current_executable(root);
    if Path::new(exe) == current {
        Check::pass(
            "server-bundle",
            format!("server runs from the phux Server bundle ({exe})"),
        )
    } else {
        Check::warn(
            "server-bundle",
            format!(
                "server runs from {exe}, not the phux Server bundle at {}",
                current.display()
            ),
            "grants given to phux Server do not reach it. When the bundle holds this build, \
             `phux upgrade` moves the server into it; a bundle from another build is ignored \
             until `phux update` (on any channel) installs a matching one",
        )
    }
}

/// The three statuses, and what macOS charges them to. Every grant not
/// given yet gets a hint naming the command that opens its System Settings
/// pane; only a denied one warns, since one not asked for yet (or unknown)
/// is not a problem until a feature needs it. A grant given after the
/// server started warns too: the programs in its panes still get "no".
fn permissions_check(report: &serde_json::Value) -> Check {
    use crate::commands::server::permissions::{
        granted_after_start, service_cli_name, service_label, status_label,
    };
    let rows: Vec<(&str, &str)> = report["permissions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            (
                row["service"].as_str().unwrap_or("?"),
                row["status"].as_str().unwrap_or("unknown"),
            )
        })
        .collect();
    let mut detail = rows
        .iter()
        .map(|(service, status)| format!("{} {}", service_label(service), status_label(status)))
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(charged) = report["responsible_path"].as_str() {
        detail = format!("{detail} (charged to {charged})");
    }
    let late: Vec<&str> = report["permissions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| granted_after_start(row))
        .map(|row| service_label(row["service"].as_str().unwrap_or("?")))
        .collect();
    let mut hints: Vec<String> = rows
        .iter()
        .filter(|(_, status)| *status != "granted")
        .map(|(service, _)| {
            let open = service_cli_name(service).unwrap_or("SERVICE");
            format!(
                "grant {} with `phux server permissions --open {open}`",
                service_label(service)
            )
        })
        .collect();
    if !late.is_empty() {
        detail = format!(
            "{detail}; {} granted after the server started",
            late.join(" and ")
        );
        hints.insert(
            0,
            "programs in panes are charged to the server, and macOS keeps the answer it had \
             when it started (`phux upgrade` keeps the process, so it does not help). Panes \
             opened before the grant keep the old answer until they are reopened: \
             `phux server restart` restarts the server (through its service unit when one is \
             installed) and reopens them"
                .to_owned(),
        );
    }
    if !late.is_empty() || rows.iter().any(|(_, status)| *status == "denied") {
        return Check::warn("permissions", detail, hints.join("\n"));
    }
    Check {
        hint: (!hints.is_empty()).then(|| hints.join("\n")),
        ..Check::pass("permissions", detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::doctor::Status;

    #[test]
    fn a_server_outside_the_bundle_is_flagged() {
        let root = Path::new("/Users/u/Library/Application Support/sh.phux/Server");
        let current = server_bundle::current_executable(root);
        let inside = serde_json::json!({"executable": current});
        assert_eq!(bundle_check(&inside, Some(root)).status, Status::Pass);
        let outside = serde_json::json!({"executable": "/Users/u/.local/bin/phux"});
        assert_eq!(bundle_check(&outside, Some(root)).status, Status::Warn);
        assert_eq!(bundle_check(&outside, None).status, Status::Pass);
    }

    #[test]
    fn the_permissions_line_names_every_status() {
        let report = serde_json::json!({
            "responsible_path": "/Applications/Ghostty.app",
            "permissions": [
                {"service": "full_disk_access", "status": "granted"},
                {"service": "screen_recording", "status": "denied"},
                {"service": "accessibility", "status": "unknown"},
            ],
        });
        let check = permissions_check(&report);
        assert_eq!(
            check.detail,
            "Full Disk Access granted, Screen Recording denied, Accessibility unknown \
             (charged to /Applications/Ghostty.app)"
        );
        assert_eq!(check.status, Status::Warn, "a denied grant is not a pass");
        assert_eq!(
            check.hint.as_deref(),
            Some(
                "grant Screen Recording with `phux server permissions --open screen-recording`\n\
                 grant Accessibility with `phux server permissions --open accessibility`"
            )
        );
    }

    /// macOS keeps a process's answers for its lifetime: a grant given
    /// while the server runs still fails in its panes, so doctor says so.
    #[test]
    fn a_grant_given_after_the_server_started_warns() {
        let report = serde_json::json!({
            "permissions": [
                {"service": "full_disk_access", "status": "denied", "at_start": "denied"},
                {"service": "screen_recording", "status": "granted", "at_start": "denied"},
                {"service": "accessibility", "status": "granted", "at_start": "granted"},
            ],
        });
        let check = permissions_check(&report);
        assert_eq!(check.status, Status::Warn);
        assert_eq!(
            check.detail,
            "Full Disk Access denied, Screen Recording granted, Accessibility granted; \
             Screen Recording granted after the server started"
        );
        let hint = check.hint.unwrap_or_default();
        assert!(hint.contains("`phux server restart`"), "{hint}");
        assert!(hint.contains("--open full-disk-access"), "{hint}");

        let at_start_unknown = serde_json::json!({
            "permissions": [{"service": "screen_recording", "status": "granted"}],
        });
        assert_eq!(
            permissions_check(&at_start_unknown).status,
            Status::Pass,
            "a server that predates at_start is not flagged"
        );
    }

    #[test]
    fn grants_not_yet_asked_for_pass() {
        let report = serde_json::json!({
            "permissions": [
                {"service": "full_disk_access", "status": "granted"},
                {"service": "accessibility", "status": "not_determined"},
            ],
        });
        let check = permissions_check(&report);
        assert_eq!(check.status, Status::Pass);
        assert_eq!(
            check.detail,
            "Full Disk Access granted, Accessibility not determined"
        );
        assert_eq!(
            check.hint.as_deref(),
            Some("grant Accessibility with `phux server permissions --open accessibility`"),
            "a grant not asked for yet still names the command that asks"
        );
        let all_granted = serde_json::json!({
            "permissions": [{"service": "full_disk_access", "status": "granted"}],
        });
        assert_eq!(permissions_check(&all_granted).hint, None);
    }
}

//! `phux server permissions`: the macOS privacy grants the running server
//! holds, and `--open` for the System Settings pane that
//! grants one (`docs/install.md#macos-permissions`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::server_bundle;
use phux_config::socket::default_socket_path;

use crate::commands::build_cli_runtime;
use crate::commands::json_err::{Refusal, codes};

/// A privacy service `--open` can show. The JSON names are accepted too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, usage::ValueEnum)]
pub(crate) enum PrivacyService {
    /// Full Disk Access.
    #[usage(alias = "full_disk_access")]
    FullDiskAccess,
    /// Screen Recording.
    #[usage(alias = "screen_recording")]
    ScreenRecording,
    /// Accessibility.
    Accessibility,
}

impl PrivacyService {
    /// The System Settings URL of this service's pane.
    const fn settings_url(self) -> &'static str {
        match self {
            Self::FullDiskAccess => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
            }
            Self::ScreenRecording => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            Self::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::FullDiskAccess => "Full Disk Access",
            Self::ScreenRecording => "Screen Recording",
            Self::Accessibility => "Accessibility",
        }
    }

    /// The `--open` value that shows this service's pane.
    const fn cli_name(self) -> &'static str {
        match self {
            Self::FullDiskAccess => "full-disk-access",
            Self::ScreenRecording => "screen-recording",
            Self::Accessibility => "accessibility",
        }
    }

    /// The service a row names (`full_disk_access`).
    fn from_wire(name: &str) -> Option<Self> {
        match name {
            "full_disk_access" => Some(Self::FullDiskAccess),
            "screen_recording" => Some(Self::ScreenRecording),
            "accessibility" => Some(Self::Accessibility),
            _ => None,
        }
    }
}

/// A service as System Settings names it, or the wire
/// name of one this binary does not know.
pub(crate) fn service_label(wire: &str) -> &str {
    PrivacyService::from_wire(wire).map_or(wire, |service| service.label())
}

/// The `--open` value for a service, when it has one.
pub(crate) fn service_cli_name(wire: &str) -> Option<&'static str> {
    PrivacyService::from_wire(wire).map(PrivacyService::cli_name)
}

/// A grant status in words: `not_determined` reads `not determined`.
pub(crate) fn status_label(status: &str) -> String {
    status.replace('_', " ")
}

/// Whether a row was granted after the server started, and applies only once a
/// new server runs. Only Full Disk Access waits for that: programs that are
/// started after the grant have the others.
pub(crate) fn granted_after_start(row: &serde_json::Value) -> bool {
    row["status"] == "granted"
        && row["service"] == "full_disk_access"
        && matches!(row["at_start"].as_str(), Some("denied" | "not_determined"))
}

/// `phux server permissions [--json] [--open SERVICE]`. Does not start a
/// server; `--open` works without one.
pub(crate) fn run(socket: Option<PathBuf>, json: bool, open: Option<PrivacyService>) -> ExitCode {
    let socket = socket.unwrap_or_else(default_socket_path);
    let status = held(&socket);
    let bundle =
        server_bundle::root().filter(|root| server_bundle::current_executable(root).is_file());
    match open {
        Some(service) => open_pane(service, json, status.ok().as_ref(), bundle.as_deref()),
        None => match status {
            Ok(report) => {
                print_report(json, report, bundle.as_deref());
                ExitCode::SUCCESS
            }
            Err(why) => why.emit(json),
        },
    }
}

/// What macOS lets the server on `socket` do, as that server says.
pub(crate) fn held(socket: &Path) -> Result<serde_json::Value, Refusal> {
    let runtime = build_cli_runtime().map_err(|why| {
        let message = format!("no connection can be made: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", 1)
    })?;
    runtime.block_on(crate::commands::verbs::permissions(socket))
}

/// A server that was started before it could say.
pub(crate) fn too_old() -> Refusal {
    Refusal::new(
        codes::SERVER_TOO_OLD,
        "the running server is too old to say what macOS lets it do",
        "`phux upgrade` hands it to the installed binary without losing sessions",
        1,
    )
}

/// Print the server's document, plus `bundle`: the `Current` bundle path
/// (or `null`) that grants should name.
fn print_report(json: bool, mut report: serde_json::Value, bundle: Option<&Path>) {
    let bundle_app = bundle.map(server_bundle::current_app);
    if json {
        if let Some(fields) = report.as_object_mut() {
            fields.insert("bundle".to_owned(), serde_json::json!(bundle_app));
        }
        outln!("{report}");
        return;
    }
    let text = |key: &str| report[key].as_str().unwrap_or("unknown").to_owned();
    let mut fields = vec![
        ("Server".to_owned(), text("executable")),
        ("Charged to".to_owned(), text("responsible_path")),
    ];
    if let Some(app) = &bundle_app {
        fields.push(("Bundle".to_owned(), app.display().to_string()));
    }
    for row in report["permissions"].as_array().into_iter().flatten() {
        let mut status = status_label(row["status"].as_str().unwrap_or("unknown"));
        if granted_after_start(row) {
            status.push_str(" after the server started; `phux doctor` says how to apply it");
        }
        fields.push((
            service_label(row["service"].as_str().unwrap_or("?")).to_owned(),
            status,
        ));
    }
    crate::human::print_key_values(&fields);
}

/// Open `service`'s System Settings pane and print the path to add there.
fn open_pane(
    service: PrivacyService,
    json: bool,
    report: Option<&serde_json::Value>,
    bundle: Option<&Path>,
) -> ExitCode {
    if !cfg!(target_os = "macos") {
        return Refusal::new(
            codes::USAGE_ERROR,
            "System Settings privacy panes exist only on macOS",
            "on this platform the server needs no privacy grants",
            2,
        )
        .emit(json);
    }
    let url = service.settings_url();
    let opened = std::process::Command::new("open")
        .arg(url)
        .status()
        .is_ok_and(|status| status.success());
    let target = grant_target(report, bundle);
    if json {
        outln!(
            "{}",
            serde_json::json!({"service": service, "url": url, "opened": opened, "path": target})
        );
    } else {
        if !opened {
            warn!("could not open System Settings; open it at {url}");
        }
        match &target {
            Some(path) => outln!(
                "In Privacy & Security > {}, turn on (or add with +){}:\n  {}",
                service.label(),
                match service {
                    PrivacyService::FullDiskAccess => " and restart the server",
                    _ => "",
                },
                path.display()
            ),
            None => outln!(
                "In Privacy & Security > {}, add the phux server.",
                service.label()
            ),
        }
    }
    if opened {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The program a grant must name: what macOS charges the running server to
/// (through `Current` when that is the bundle), else the installed bundle.
fn grant_target(report: Option<&serde_json::Value>, bundle: Option<&Path>) -> Option<PathBuf> {
    let responsible = report
        .and_then(|report| report["responsible_path"].as_str())
        .map(PathBuf::from);
    match (responsible, bundle) {
        (Some(path), Some(root)) if path.starts_with(root) => {
            Some(server_bundle::current_app(root))
        }
        (Some(path), _) => Some(path),
        (None, Some(root)) => Some(server_bundle::current_app(root)),
        (None, None) => None,
    }
}

impl serde::Serialize for PrivacyService {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::FullDiskAccess => "full_disk_access",
            Self::ScreenRecording => "screen_recording",
            Self::Accessibility => "accessibility",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_grant_that_needs_a_new_server_asks_for_one() {
        let row = |service, status, at_start| {
            let row = serde_json::json!({
                "service": service, "status": status, "at_start": at_start,
            });
            granted_after_start(&row)
        };
        assert!(row("full_disk_access", "granted", "denied"));
        assert!(!row("full_disk_access", "granted", "granted"));
        assert!(!row("full_disk_access", "denied", "denied"));
        assert!(!row("screen_recording", "granted", "not_determined"));
        assert!(!row("accessibility", "granted", "not_determined"));
    }

    #[test]
    fn a_grant_names_the_bundle_through_current() {
        let root = Path::new("/Users/u/Library/Application Support/sh.phux/Server");
        let current = server_bundle::current_app(root);
        let resolved = serde_json::json!({
            "responsible_path": format!("{}/Versions/v1.2.3/phux Server.app", root.display())
        });
        assert_eq!(
            grant_target(Some(&resolved), Some(root)),
            Some(current.clone())
        );
        // A next build's bundle is the same program, named through Current.
        let next = serde_json::json!({
            "responsible_path": format!(
                "{}/Versions/next.0123456789abcdef0123456789abcdef01234567/phux Server.app",
                root.display()
            )
        });
        assert_eq!(grant_target(Some(&next), Some(root)), Some(current.clone()));
        // A server run in the foreground is charged to its terminal.
        let terminal = serde_json::json!({"responsible_path": "/Applications/Ghostty.app"});
        assert_eq!(
            grant_target(Some(&terminal), Some(root)),
            Some(PathBuf::from("/Applications/Ghostty.app"))
        );
        assert_eq!(grant_target(None, Some(root)), Some(current));
        assert_eq!(grant_target(None, None), None);
    }
}

//! Catalog availability and live local activation are independent checks.
use std::path::Path;
use std::time::Duration;

use phux_plugin::activation::{self, ActivationStatus, LiveObserver, Observation, ReloadStatus};
use phux_plugin::catalog::{CatalogSnapshot, CatalogStatus};

use super::{Check, cli_runtime};

pub(super) fn check(socket: &Path) -> Check {
    let source = match CatalogSnapshot::load(&phux_config::loader::config_path(), 0) {
        Ok(source) => source,
        Err(error) => return Check::fail("plugins", error.to_string(), "run `phux config check`"),
    };
    if let Some(check) = broken_catalog(&source) {
        return check;
    }
    let observation = cli_runtime().map_or_else(
        |_| activation::read_observation(&phux_config::instance::state_dir(), None),
        |runtime| runtime.block_on(observe(socket, &source)),
    );
    summarize(observation)
}

fn broken_catalog(source: &CatalogSnapshot) -> Option<Check> {
    let broken: Vec<_> = source
        .rows
        .iter()
        .filter(|row| {
            matches!(row.status, CatalogStatus::Invalid | CatalogStatus::Conflict)
                || !row.invalid_contributions.is_empty()
        })
        .map(|row| {
            format!(
                "{}: {}",
                row.manifest_path.display(),
                row.diagnostics
                    .iter()
                    .chain(&row.invalid_contributions)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })
        .take(3)
        .collect();
    if broken.is_empty() {
        return None;
    }
    Some(Check::fail(
        "plugins",
        broken.join("; "),
        "run `phux plugin validate`; rejected reloads retain the last working activation",
    ))
}

async fn observe(socket: &Path, source: &CatalogSnapshot) -> Observation {
    let connection = tokio::time::timeout(
        Duration::from_secs(2),
        phux_client::attach::connection::Connection::connect(socket),
    )
    .await;
    let state = phux_config::instance::state_dir();
    let Ok(Ok(connection)) = connection else {
        return activation::read_observation(&state, None);
    };
    let Some(incarnation) = connection.server_id() else {
        return activation::read_observation(&state, None);
    };
    // Keep this negotiated local connection alive throughout the filesystem read.
    activation::read_observation(
        &state,
        Some(&LiveObserver {
            socket,
            server_incarnation: incarnation,
            peer_pid: connection.peer_pid(),
            source,
        }),
    )
}

pub(super) fn summarize(observation: Observation) -> Check {
    let report = match observation {
        Observation::Current(report) => report,
        Observation::Unknown { reason, last } => {
            if let Some(rejected) = last.as_ref().and_then(|report| report.rejected.as_ref()) {
                return Check::fail(
                    "plugins",
                    format!(
                        "reload rejected: {}; {reason}; previous generation retained",
                        rejected.reason
                    ),
                    "fix the rejected source and run `phux config reload`",
                );
            }
            return Check::warn(
                "plugins",
                format!("runtime activation unknown: {reason}"),
                "reach the local server and run `phux config reload`; installed manifests alone do not establish activation",
            );
        }
    };
    if let Some(rejected) = &report.rejected {
        return Check::fail(
            "plugins",
            format!(
                "generation {} retained; reload rejected: {}",
                report.generation, rejected.reason
            ),
            "fix preparation and run `phux config reload`",
        );
    }
    if empty_reconciled(&report) {
        return Check::pass(
            "plugins",
            format!(
                "none configured; local server generation {} reconciled with no owned entries",
                report.generation
            ),
        );
    }
    let details = report
        .entries
        .iter()
        .map(|entry| {
            format!(
                "{}/{} {:?}: {}",
                entry.plugin_id, entry.entry_id, entry.status, entry.reason
            )
        })
        .take(8)
        .collect::<Vec<_>>()
        .join("; ");
    let detail = format!(
        "local server generation {}, reload {:?}; {details}",
        report.generation, report.reload
    );
    if report.entries.iter().any(|entry| {
        matches!(
            entry.status,
            ActivationStatus::Error | ActivationStatus::GaveUp
        )
    }) {
        return Check::fail(
            "plugins",
            detail,
            "inspect `phux plugin log --startup` and fix the failed command",
        );
    }
    if report.reload != ReloadStatus::Reconciled
        || report.entries.is_empty()
        || report.entries.iter().any(|entry| {
            !matches!(
                entry.status,
                ActivationStatus::Running | ActivationStatus::Active
            )
        })
    {
        return Check::warn(
            "plugins",
            detail,
            "queued reload is not reconciliation; client contributions are not observed by the server",
        );
    }
    Check::pass(
        "plugins",
        format!("{detail}; server-owned entries only, not client activation"),
    )
}

fn empty_reconciled(report: &activation::ActivationReport) -> bool {
    report.reload == ReloadStatus::Reconciled
        && report.source.rows.is_empty()
        && report.entries.is_empty()
}

#[cfg(test)]
mod tests {
    use super::super::Status;
    use super::*;

    #[test]
    fn unreachable_and_source_mismatch_are_unknown_not_active() {
        for reason in ["local observer unavailable", "configured source differs"] {
            let check = summarize(Observation::Unknown {
                reason: reason.into(),
                last: None,
            });
            assert_eq!(check.status, Status::Warn);
            assert!(check.detail.contains("unknown"));
        }
    }

    fn observed(status: ActivationStatus, reload: ReloadStatus) -> Observation {
        use activation::{ActivationReport, EntryObservation};
        Observation::Current(Box::new(ActivationReport {
            schema_version: 1,
            server_incarnation: vec![1; 16],
            server_pid: 1,
            socket: "/unused-test.sock".into(),
            socket_device: 1,
            socket_inode: 1,
            observed_unix_ms: activation::unix_ms(),
            generation: 3,
            requested: 1,
            reconciled: 1,
            reload,
            rejected: None,
            source: CatalogSnapshot::from_entries(Path::new("/tmp"), &[], 0),
            entries: vec![EntryObservation {
                plugin_id: "test".into(),
                entry_id: "web".into(),
                kind: "startup".into(),
                plugin_root: "/tmp".into(),
                status,
                pid: None,
                retry_after_ms: None,
                reason: "observed transition".into(),
            }],
        }))
    }

    #[test]
    fn doctor_preserves_each_observed_health_and_reload_distinction() {
        for (state, expected) in [
            (ActivationStatus::Running, Status::Pass),
            (ActivationStatus::Active, Status::Pass),
            (ActivationStatus::Stopped, Status::Warn),
            (ActivationStatus::Backoff, Status::Warn),
            (ActivationStatus::CapSkipped, Status::Warn),
            (ActivationStatus::RestartRequired, Status::Warn),
            (ActivationStatus::GaveUp, Status::Fail),
            (ActivationStatus::Error, Status::Fail),
        ] {
            assert_eq!(
                summarize(observed(state, ReloadStatus::Reconciled)).status,
                expected,
                "{state:?}"
            );
        }
        assert_eq!(
            summarize(observed(ActivationStatus::Running, ReloadStatus::Pending)).status,
            Status::Warn
        );
        let Observation::Current(mut report) =
            observed(ActivationStatus::Running, ReloadStatus::Rejected)
        else {
            panic!("test report");
        };
        report.rejected = Some(activation::RejectedGeneration {
            requested: 2,
            reason: "bad replacement".into(),
        });
        let unknown = Observation::Unknown {
            reason: "configured source differs".into(),
            last: Some(report),
        };
        assert_eq!(summarize(unknown).status, Status::Fail);
    }

    #[test]
    fn empty_intent_does_not_hide_unreconciled_or_unreachable_activation() {
        let Observation::Current(mut report) =
            observed(ActivationStatus::Running, ReloadStatus::Reconciled)
        else {
            panic!("test report");
        };
        report.entries.clear();
        assert_eq!(
            summarize(Observation::Current(report.clone())).status,
            Status::Pass
        );
        report.reload = ReloadStatus::Pending;
        assert_eq!(summarize(Observation::Current(report)).status, Status::Warn);
        assert_eq!(
            summarize(activation::read_observation(Path::new("/unused"), None)).status,
            Status::Warn
        );
    }

    #[test]
    fn broken_rows_are_not_hidden_by_valid_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let source = CatalogSnapshot::from_entries(
            tmp.path(),
            &[phux_config::plugin::PluginConfigEntry {
                manifest: tmp.path().join("missing.toml"),
                enabled: true,
            }],
            0,
        );
        assert_eq!(broken_catalog(&source).unwrap().status, Status::Fail);
    }
}

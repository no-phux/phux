use super::super::Status;
use super::*;
use phux_plugin::activation::Observation;
use phux_plugin::health::{PackageFact, PackageObservation, PackageState};

mod package;

fn source(root: &Path, body: &str) -> CatalogSnapshot {
    let path = root.join("phux-plugin.toml");
    std::fs::write(&path, format!("id = 'doctor.health'\nname = 'Doctor health'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n{body}")).unwrap();
    CatalogSnapshot::from_entries(
        &root.join("config.toml"),
        &[phux_config::plugin::PluginConfigEntry {
            manifest: path,
            enabled: true,
        }],
        3,
    )
}

fn observed(
    source: &CatalogSnapshot,
    status: ActivationStatus,
    reload: ReloadStatus,
) -> Observation {
    Observation::Current(Box::new(activation::ActivationReport {
        schema_version: 1,
        server_incarnation: vec![1; 16],
        server_pid: 1,
        socket: "/unused-test.sock".into(),
        socket_device: 1,
        socket_inode: 1,
        observed_unix_ms: activation::unix_ms(),
        generation: 4,
        requested: 2,
        reconciled: 2,
        reload,
        rejected: None,
        source: source.clone(),
        entries: vec![activation::EntryObservation {
            plugin_id: "doctor.health".into(),
            entry_id: "web".into(),
            kind: "startup".into(),
            plugin_root: source
                .manifests
                .first()
                .map_or_else(|| "/tmp".into(), |manifest| manifest.plugin_root.clone()),
            status,
            pid: None,
            retry_after_ms: None,
            reason: "observed transition".into(),
        }],
    }))
}

#[test]
fn doctor_uses_common_owner_facts_and_does_not_promote_manifests_to_installed_or_client_active() {
    let tmp = tempfile::tempdir().unwrap();
    let source = source(
        tmp.path(),
        "[[actions]]\nid = 'main'\ntitle = 'Main'\ncommand = ['/usr/bin/true']\n[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n",
    );
    let server = observed(&source, ActivationStatus::Running, ReloadStatus::Reconciled);
    let report = health::project_health(&source, None, None, Some(&server)).unwrap();
    assert!(report.plugins[0].package.value.is_none());
    assert!(
        report.plugins[0].contributions[0]
            .activation
            .value
            .is_none()
    );
    let check = summarize(&report);
    assert_eq!(check.status, Status::Warn);
    assert!(check.detail.contains("frontend unknown"));
    assert!(check.detail.contains("package unknown"));
}

#[test]
fn observed_startup_states_and_reload_outcomes_remain_distinct() {
    let tmp = tempfile::tempdir().unwrap();
    let source = source(
        tmp.path(),
        "[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n",
    );
    let facts = [PackageFact {
        manifest_path: source.rows[0].manifest_path.clone(),
        plugin_id: Some("doctor.health".into()),
        state: PackageState::Linked {
            root: source.manifests[0].plugin_root.clone(),
        },
        version: Some("0.1.0".into()),
        reason: "package owner verified the developer link".into(),
    }];
    let package = PackageObservation {
        observer: "test-package-owner",
        generation: Some(1),
        facts: &facts,
    };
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
        let server = observed(&source, state, ReloadStatus::Reconciled);
        let report = health::project_health(&source, Some(&package), None, Some(&server)).unwrap();
        assert_eq!(summarize(&report).status, expected, "{state:?}");
    }
    let pending = observed(&source, ActivationStatus::Running, ReloadStatus::Pending);
    let report = health::project_health(&source, Some(&package), None, Some(&pending)).unwrap();
    assert_eq!(summarize(&report).status, Status::Warn);
    assert!(summarize(&report).detail.contains("Pending"));
}

#[test]
fn missing_broken_disabled_rows_survive_the_same_projection_used_by_doctor() {
    let tmp = tempfile::tempdir().unwrap();
    let valid = source(tmp.path(), "");
    let entries = [
        phux_config::plugin::PluginConfigEntry {
            manifest: valid.rows[0].manifest_path.clone(),
            enabled: false,
        },
        phux_config::plugin::PluginConfigEntry {
            manifest: tmp.path().join("missing.toml"),
            enabled: true,
        },
    ];
    let source = CatalogSnapshot::from_entries(&tmp.path().join("config.toml"), &entries, 8);
    let report = health::project_health(&source, None, None, None).unwrap();
    assert_eq!(report.plugins.len(), 2);
    assert!(!report.plugins[0].enabled);
    assert_eq!(report.plugins[1].plugin_id, None);
    let check = summarize(&report);
    assert_eq!(check.status, Status::Fail);
    assert!(check.detail.contains("missing.toml"));
}

#[test]
fn empty_intent_and_unknown_or_rejected_observer_never_fabricate_reconciliation() {
    let tmp = tempfile::tempdir().unwrap();
    let empty = CatalogSnapshot::from_entries(tmp.path(), &[], 0);
    let unknown = health::project_health(&empty, None, None, None).unwrap();
    assert_eq!(summarize(&unknown).status, Status::Warn);
    let Observation::Current(mut server) =
        observed(&empty, ActivationStatus::Running, ReloadStatus::Reconciled)
    else {
        panic!("test report");
    };
    server.entries.clear();
    let current = Observation::Current(server.clone());
    let report = health::project_health(&empty, None, None, Some(&current)).unwrap();
    assert_eq!(summarize(&report).status, Status::Pass);
    server.rejected = Some(activation::RejectedGeneration {
        requested: 3,
        reason: "bad replacement".into(),
    });
    let rejected = Observation::Unknown {
        reason: "configured source differs".into(),
        last: Some(server),
    };
    let report = health::project_health(&empty, None, None, Some(&rejected)).unwrap();
    assert_eq!(summarize(&report).status, Status::Fail);
    assert!(report.server.value.is_none());
}

use super::*;

#[test]
fn known_provenance_is_readable_and_missing_or_failed_never_passes() {
    let tmp = tempfile::tempdir().unwrap();
    let source = source(
        tmp.path(),
        "[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n",
    );
    let server = observed(&source, ActivationStatus::Running, ReloadStatus::Reconciled);
    let root = source.manifests[0].plugin_root.clone();
    for (state, label, healthy) in [
        (
            PackageState::Linked { root: root.clone() },
            "1 linked",
            true,
        ),
        (
            PackageState::Installed {
                root,
                revision: "verified-content-address".into(),
            },
            "1 installed",
            true,
        ),
        (PackageState::Missing, "package missing", false),
        (PackageState::Failed, "package failed", false),
    ] {
        let facts = [PackageFact {
            manifest_path: source.rows[0].manifest_path.clone(),
            plugin_id: source.rows[0].plugin_id.clone(),
            state,
            version: None,
            reason: "precise package owner evidence".into(),
        }];
        let packages = PackageObservation {
            observer: "fixture-package",
            generation: None,
            facts: &facts,
        };
        let report = health::project_health(&source, Some(&packages), None, Some(&server)).unwrap();
        let check = summarize(&report);
        if healthy {
            assert_eq!(check.status, Status::Pass);
            assert!(check.detail.contains(label), "{}", check.detail);
            assert!(!check.detail.contains("package unknown"));
        } else {
            assert_ne!(check.status, Status::Pass);
            assert!(package_warning(&report.plugins[0]).unwrap().contains(label));
        }
        assert!(report.frontend.value.is_none());
        assert!(check.detail.contains("frontend unknown") || check.status == Status::Fail);
    }
}

#[test]
fn unavailable_package_owner_keeps_its_reason_and_does_not_downgrade_catalog_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let source = CatalogSnapshot::from_entries(tmp.path(), &[], 0);
    let Observation::Current(mut server) =
        observed(&source, ActivationStatus::Running, ReloadStatus::Reconciled)
    else {
        unreachable!()
    };
    server.entries.clear();
    let report =
        health::project_health(&source, None, None, Some(&Observation::Current(server))).unwrap();
    for reason in [
        "package writer busy",
        "unsupported future lock format",
        "publication pending recovery",
    ] {
        let unavailable = Err::<PackageEvidence, _>(reason.into());
        let check = with_package_diagnostics(summarize(&report), &unavailable);
        assert_eq!(check.status, Status::Warn);
        assert!(check.detail.contains(reason));
    }
    let broken = CatalogSnapshot::from_entries(
        tmp.path(),
        &[phux_config::plugin::PluginConfigEntry {
            manifest: tmp.path().join("missing.toml"),
            enabled: true,
        }],
        1,
    );
    let report = health::project_health(&broken, None, None, None).unwrap();
    let check = with_package_diagnostics(summarize(&report), &Err("package writer busy".into()));
    assert_eq!(check.status, Status::Fail);
    assert!(check.detail.contains("missing.toml"));
    assert!(check.detail.contains("package writer busy"));
    let bounded = bounded_owner_reason(&"é".repeat(4096));
    assert!(bounded.len() <= 2048);
}

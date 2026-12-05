use super::*;
#[cfg(unix)]
use crate::activation::{self, ActivationReport, LiveObserver, Observation};
use crate::catalog::Contribution;
use std::path::Path;

#[cfg(unix)]
mod scope;

const ACTION: &str = "[[actions]]\nid = 'main'\ntitle = 'Main'\ncommand = ['/usr/bin/true']\n";
const STARTUP: &str = "[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n";

fn catalog(root: &Path, body: &str, generation: u64) -> CatalogSnapshot {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join("ui.js"), "export default {};\n").unwrap();
    let path = root.join("phux-plugin.toml");
    std::fs::write(&path, format!("id = 'test.health'\nname = 'Health'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n{body}")).unwrap();
    CatalogSnapshot::from_entries(
        &root.join("config.toml"),
        &[phux_config::plugin::PluginConfigEntry {
            manifest: path,
            enabled: true,
        }],
        generation,
    )
}

fn client<'a>(
    catalog: &'a CatalogSnapshot,
    active: &'a BTreeSet<ContributionId>,
    active_ui: &'a BTreeSet<String>,
) -> FrontendObservation<'a> {
    FrontendObservation {
        adapter: "test-tui",
        incarnation: "local-client-1",
        catalog,
        supported_kinds: &[ContributionKind::Action],
        capabilities: &[Capability::ClientPick],
        active,
        overrides: &[],
        ui: UiSupport {
            supported: false,
            reason: "TUI has no confined JavaScript tier".into(),
        },
        ui_overrides: &[],
        active_ui,
        rejected: None,
    }
}

#[cfg(unix)]
fn server_report(source: &CatalogSnapshot, socket: &Path) -> ActivationReport {
    let (socket_device, socket_inode) = activation::socket_identity(socket).unwrap();
    ActivationReport {
        schema_version: 1,
        server_incarnation: vec![7; 16],
        server_pid: i32::try_from(std::process::id()).unwrap(),
        socket: socket.to_path_buf(),
        socket_device,
        socket_inode,
        observed_unix_ms: activation::unix_ms(),
        generation: 5,
        requested: 2,
        reconciled: 2,
        reload: ReloadStatus::Reconciled,
        rejected: None,
        source: source.clone(),
        entries: vec![EntryObservation {
            plugin_id: "test.health".into(),
            entry_id: "web".into(),
            kind: "startup".into(),
            plugin_root: source.manifests[0].plugin_root.clone(),
            status: ActivationStatus::Running,
            pid: Some(123),
            retry_after_ms: None,
            reason: "unit projection observation".into(),
        }],
    }
}

#[test]
fn undeclared_native_and_script_registrations_are_reported_not_silently_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let source = CatalogSnapshot::from_entries(tmp.path(), &[], 4);
    let active = BTreeSet::from([ContributionId::action("removed.plugin", "orphan")]);
    let active_ui = BTreeSet::from(["removed.plugin".into()]);
    let observer = client(&source, &active, &active_ui);
    let report = project_health(&source, None, Some(&observer), None).unwrap();
    assert!(report.plugins.is_empty());
    assert_eq!(report.errors.len(), 2);
    assert!(
        report
            .errors
            .iter()
            .any(|reason| reason.contains("outside its installed catalog"))
    );
    assert!(
        report
            .errors
            .iter()
            .any(|reason| reason.contains("undeclared confined UI"))
    );
}

#[test]
fn readable_manifests_do_not_prove_packages_frontends_or_processes() {
    let tmp = tempfile::tempdir().unwrap();
    let source = catalog(tmp.path(), &format!("{ACTION}{STARTUP}"), 3);
    let report = project_health(&source, None, None, None).unwrap();
    let row = &report.plugins[0];
    assert_eq!(row.version.value.as_deref(), Some("0.1.0"));
    assert!(row.package.value.is_none());
    assert!(row.contributions[0].activation.value.is_none());
    assert!(row.runtime[0].activation.value.is_none());
    assert!(report.frontend.value.is_none());
    assert!(report.server.value.is_none());
    assert!(report.errors.is_empty());
}

#[test]
fn calling_frontend_reports_actual_typed_registration_and_partial_effect_support() {
    let tmp = tempfile::tempdir().unwrap();
    let body = "[[actions]]\nid = 'main'\ntitle = 'Main'\ncommand = ['/usr/bin/true']\nprotocol = 'stdio-v1'\ncapabilities = ['client.pick', 'panes.paste']\n[[panes]]\nid = 'main'\ntitle = 'Pane'\ncommand = ['/bin/cat']\nplacement = 'split'\n";
    let source = catalog(tmp.path(), body, 7);
    assert!(!source.has_errors(), "{source:?}");
    let active = BTreeSet::from([ContributionId::action("test.health", "main")]);
    let active_ui = BTreeSet::new();
    let observer = client(&source, &active, &active_ui);
    let report = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(report.frontend.value.as_ref().unwrap().generation, 7);
    let action = &report.plugins[0].contributions[0];
    assert_eq!(action.activation.value, Some(ContributionState::Active));
    assert_eq!(action.supported.value, Some(ContributionSupport::Partial));
    assert_eq!(action.unsupported_capabilities, [Capability::PanesPaste]);
    let pane = &report.plugins[0].contributions[1];
    assert_eq!(pane.id.kind, ContributionKind::Pane);
    assert_eq!(pane.supported.value, Some(ContributionSupport::Unsupported));
    assert!(pane.supported.reason.contains("does not implement Pane"));
    assert_eq!(pane.activation.value, Some(ContributionState::Inactive));
    assert!(
        report.server.value.is_none(),
        "native registration never proves server state"
    );
}

#[test]
fn native_ui_support_and_real_script_instances_are_not_silently_omitted() {
    let tmp = tempfile::tempdir().unwrap();
    let source = catalog(
        tmp.path(),
        "[ui]\nentry = 'ui.js'\ncontract = '0.2'\ncapabilities = ['panes.read']\n",
        4,
    );
    assert!(!source.has_errors(), "{source:?}");
    let active = BTreeSet::new();
    let active_ui = BTreeSet::from(["test.health".to_owned()]);
    let mut observer = client(&source, &active, &active_ui);
    let unsupported = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(
        unsupported.plugins[0].ui[0].supported.value,
        Some(ContributionSupport::Unsupported)
    );
    assert!(
        unsupported.plugins[0].ui[0].activation.value.is_none(),
        "contradictory script facts fail closed"
    );
    observer.adapter = "test-rune";
    observer.ui = UiSupport {
        supported: true,
        reason: "actual confined UI instance table and permissions admitted".into(),
    };
    let instantiated = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(
        instantiated.plugins[0].ui[0].activation.value,
        Some(ContributionState::Active)
    );
    let no_instances = BTreeSet::new();
    observer.active_ui = &no_instances;
    let ui_failure = [UiOverride {
        plugin_id: "test.health".into(),
        support: ContributionSupport::Supported,
        state: Some(ContributionState::Failed),
        reason: "confined engine initialization failed: script threw".into(),
    }];
    observer.ui_overrides = &ui_failure;
    let failed = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(
        failed.plugins[0].ui[0].activation.value,
        Some(ContributionState::Failed)
    );
    assert!(
        failed
            .errors
            .iter()
            .any(|error| error.contains("script threw"))
    );
    let partial_ui = [UiOverride {
        support: ContributionSupport::Partial,
        state: None,
        reason: "storage capability unavailable in this frontend".into(),
        ..ui_failure[0].clone()
    }];
    observer.ui_overrides = &partial_ui;
    let partial = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(
        partial.plugins[0].ui[0].supported.value,
        Some(ContributionSupport::Partial)
    );
    assert!(
        partial.plugins[0].ui[0]
            .supported
            .reason
            .contains("storage")
    );
}

#[test]
fn rejected_source_preserves_known_calling_frontend_activity_and_version() {
    let tmp = tempfile::tempdir().unwrap();
    let installed = catalog(tmp.path(), ACTION, 8);
    std::fs::write(tmp.path().join("phux-plugin.toml"), "broken = [").unwrap();
    let current = CatalogSnapshot::from_entries(
        &tmp.path().join("config.toml"),
        &[phux_config::plugin::PluginConfigEntry {
            manifest: tmp.path().join("phux-plugin.toml"),
            enabled: true,
        }],
        9,
    );
    let active = BTreeSet::from([ContributionId::action("test.health", "main")]);
    let active_ui = BTreeSet::new();
    let mut observer = client(&installed, &active, &active_ui);
    observer.rejected = Some("new manifest was rejected");
    let report = project_health(&current, None, Some(&observer), None).unwrap();
    let row = &report.plugins[0];
    assert_eq!(row.plugin_id, None);
    assert_eq!(row.validation.value, Some(false));
    assert!(row.version.value.is_none());
    assert_eq!(row.frontend_version.value.as_deref(), Some("0.1.0"));
    assert_eq!(
        row.retained_contributions[0].activation.value,
        Some(ContributionState::Active)
    );
    assert_eq!(row.retained_contributions[0].activation.generation, Some(8));
    assert!(
        !report
            .frontend
            .value
            .as_ref()
            .unwrap()
            .matches_configured_source
    );
    assert!(!report.errors.is_empty());
}

#[test]
fn replacement_declaration_never_borrows_old_same_id_registration() {
    let tmp = tempfile::tempdir().unwrap();
    let installed = catalog(tmp.path(), ACTION, 1);
    let current = catalog(
        tmp.path(),
        &ACTION.replace("/usr/bin/true", "/bin/false"),
        2,
    );
    let active = BTreeSet::from([ContributionId::action("test.health", "main")]);
    let active_ui = BTreeSet::new();
    let observer = client(&installed, &active, &active_ui);
    let report = project_health(&current, None, Some(&observer), None).unwrap();
    assert_eq!(
        report.plugins[0].contributions[0].activation.value,
        Some(ContributionState::Inactive)
    );
    assert_eq!(
        report.plugins[0].retained_contributions[0].activation.value,
        Some(ContributionState::Active)
    );
    let empty = CatalogSnapshot::from_entries(tmp.path(), &[], 3);
    let removed = project_health(&empty, None, Some(&observer), None).unwrap();
    assert!(!removed.plugins[0].configured);
    assert!(!removed.plugins[0].enabled);
    assert_eq!(
        removed.plugins[0].retained_contributions[0]
            .activation
            .value,
        Some(ContributionState::Active)
    );
}

#[test]
fn actual_package_provenance_is_distinct_from_configuration_and_ambiguous_records() {
    let tmp = tempfile::tempdir().unwrap();
    let source = catalog(tmp.path(), ACTION, 1);
    let fact = PackageFact {
        manifest_path: source.rows[0].manifest_path.clone(),
        plugin_id: Some("test.health".into()),
        state: PackageState::Installed {
            root: source.manifests[0].plugin_root.clone(),
            revision: "verified-revision".into(),
        },
        version: Some("0.0.9".into()),
        reason: "package owner verified lock and exact retained content".into(),
    };
    let facts = [fact.clone()];
    let package = PackageObservation {
        observer: "package-owner/lock-v2",
        generation: Some(41),
        facts: &facts,
    };
    let report = project_health(&source, Some(&package), None, None).unwrap();
    assert!(matches!(
        report.plugins[0].package.value,
        Some(PackageState::Installed { .. })
    ));
    assert_eq!(report.plugins[0].package.generation, Some(41));
    assert_eq!(report.plugins[0].version.value.as_deref(), Some("0.1.0"));
    assert_eq!(
        report.plugins[0].package_version.value.as_deref(),
        Some("0.0.9")
    );
    let duplicates = [fact.clone(), fact.clone()];
    let ambiguous = PackageObservation {
        facts: &duplicates,
        ..package
    };
    assert!(
        project_health(&source, Some(&ambiguous), None, None)
            .unwrap()
            .plugins[0]
            .package
            .value
            .is_none()
    );
    let mut other_root = fact.clone();
    other_root.state = PackageState::Installed {
        root: tmp.path().join("another-revision"),
        revision: "other".into(),
    };
    let other_facts = [other_root];
    let other = PackageObservation {
        facts: &other_facts,
        ..package
    };
    assert!(
        project_health(&source, Some(&other), None, None)
            .unwrap()
            .plugins[0]
            .package
            .value
            .is_none()
    );
    let mut empty_revision = fact.clone();
    empty_revision.state = PackageState::Installed {
        root: source.manifests[0].plugin_root.clone(),
        revision: String::new(),
    };
    let empty_facts = [empty_revision];
    let empty = PackageObservation {
        facts: &empty_facts,
        ..package
    };
    assert!(
        project_health(&source, Some(&empty), None, None)
            .unwrap()
            .plugins[0]
            .package
            .value
            .is_none()
    );
    let mut wrong = fact;
    wrong.plugin_id = Some("another-plugin".into());
    let wrong_facts = [wrong];
    let mismatched = PackageObservation {
        facts: &wrong_facts,
        ..package
    };
    assert!(
        project_health(&source, Some(&mismatched), None, None)
            .unwrap()
            .plugins[0]
            .package
            .value
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn validated_server_only_and_cached_or_unknown_evidence_never_supplies_activity() {
    let tmp = tempfile::tempdir().unwrap();
    let source = catalog(&tmp.path().join("plugin"), STARTUP, 1);
    let socket = tmp.path().join("private.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let mut report = server_report(&source, &socket);
    activation::write_report(tmp.path(), &report).unwrap();
    let live = LiveObserver {
        socket: &socket,
        server_incarnation: &[7; 16],
        peer_pid: Some(report.server_pid),
        source: &source,
    };
    let observed = activation::read_observation(tmp.path(), Some(&live));
    let health = project_health(&source, None, None, Some(&observed)).unwrap();
    assert_eq!(
        health.plugins[0].runtime[0].activation.value,
        Some(ActivationStatus::Running)
    );
    assert!(health.frontend.value.is_none());
    let unknown = Observation::Unknown {
        reason: "current source mismatch".into(),
        last: Some(Box::new(report.clone())),
    };
    let unknown_health = project_health(&source, None, None, Some(&unknown)).unwrap();
    assert!(
        unknown_health.plugins[0].runtime[0]
            .activation
            .value
            .is_none()
    );
    let mut future = report.clone();
    future.observed_unix_ms = activation::unix_ms().saturating_add(60_000);
    let future = Observation::Current(Box::new(future));
    assert!(
        project_health(&source, None, None, Some(&future))
            .unwrap()
            .server
            .value
            .is_none()
    );
    report.observed_unix_ms = 0;
    let stale = Observation::Current(Box::new(report));
    assert!(
        project_health(&source, None, None, Some(&stale))
            .unwrap()
            .plugins[0]
            .runtime[0]
            .activation
            .value
            .is_none()
    );
}

#[test]
fn excluded_declarations_and_dependent_profiles_have_precise_typed_reasons() {
    let tmp = tempfile::tempdir().unwrap();
    let source = catalog(
        tmp.path(),
        "[[actions]]\nid = 'hidden'\ntitle = 'Hidden'\ncommand = ['/usr/bin/true']\nplatforms = []\n[[profiles]]\nid = 'blocked'\ntitle = 'Blocked'\nactions = ['hidden']\n",
        1,
    );
    let report = project_health(&source, None, None, None).unwrap();
    assert_eq!(report.plugins[0].contributions.len(), 2);
    assert!(
        report.plugins[0]
            .contributions
            .iter()
            .any(|entry| entry.id.kind == ContributionKind::Profile
                && entry.supported.reason.contains("excluded dependencies"))
    );
    let excluded = &report.plugins[0].contributions[0];
    assert_eq!(excluded.id.kind, ContributionKind::Action);
    assert_eq!(
        excluded.supported.value,
        Some(ContributionSupport::Unsupported)
    );
    assert!(
        excluded
            .supported
            .reason
            .contains("excludes current platform")
    );
    assert!(
        excluded.activation.value.is_none(),
        "catalog exclusion is not another frontend's retirement proof"
    );
    let active = BTreeSet::new();
    let active_ui = BTreeSet::new();
    let observer = client(&source, &active, &active_ui);
    let local = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(
        local.plugins[0].contributions[0].activation.value,
        Some(ContributionState::Inactive)
    );
}

#[test]
fn oversized_projections_fail_explicitly_instead_of_dropping_configured_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let mut source = catalog(tmp.path(), &format!("{ACTION}{STARTUP}"), 1);
    source.rows = vec![source.rows[0].clone(); MAX_HEALTH_ROWS + 1];
    assert!(matches!(
        project_health(&source, None, None, None),
        Err(HealthReportError::Rows)
    ));
    source.rows.truncate(MAX_HEALTH_ROWS);
    for row in &mut source.rows {
        row.diagnostics = vec!["\u{0001}".repeat(2048)];
    }
    assert!(matches!(
        project_health(&source, None, None, None),
        Err(HealthReportError::Encoding(_))
    ));
    source.rows.truncate(1);
    source.rows[0].diagnostics.clear();
    source.manifests[0].startup =
        vec![source.manifests[0].startup[0].clone(); MAX_HEALTH_CONTRIBUTIONS + 1];
    assert!(matches!(
        project_health(&source, None, None, None),
        Err(HealthReportError::Contributions)
    ));
}

#[test]
fn caller_override_reports_actual_failure_and_never_fabricates_registration() {
    let tmp = tempfile::tempdir().unwrap();
    let source = catalog(tmp.path(), ACTION, 3);
    assert!(matches!(
        source.entries[0].contribution,
        Contribution::Action(_)
    ));
    let active = BTreeSet::new();
    let active_ui = BTreeSet::new();
    let mut observer = client(&source, &active, &active_ui);
    let override_active = [ContributionOverride {
        id: source.entries[0].id.clone(),
        support: ContributionSupport::Supported,
        state: Some(ContributionState::Active),
        reason: "contradicts empty native registration set".into(),
    }];
    observer.overrides = &override_active;
    assert!(
        project_health(&source, None, Some(&observer), None)
            .unwrap()
            .plugins[0]
            .contributions[0]
            .activation
            .value
            .is_none()
    );
    let failed = [ContributionOverride {
        state: Some(ContributionState::Failed),
        reason: "native projection failed to register widget".into(),
        ..override_active[0].clone()
    }];
    observer.overrides = &failed;
    let report = project_health(&source, None, Some(&observer), None).unwrap();
    assert_eq!(
        report.plugins[0].contributions[0].activation.value,
        Some(ContributionState::Failed)
    );
    assert!(!report.errors.is_empty());
}

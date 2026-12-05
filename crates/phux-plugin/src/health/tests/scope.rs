use super::*;
use phux_config::plugin::PluginConfigEntry;

fn revision(root: &Path, version: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join("ui.js"), "export default {};\n").unwrap();
    let path = root.join("phux-plugin.toml");
    std::fs::write(&path, format!("id = 'test.health'\nname = 'Health'\nversion = '{version}'\nmin_phux_version = '0.0.1'\n{body}")).unwrap();
    path
}

fn configured(root: &Path, entries: &[(PathBuf, bool)], generation: u64) -> CatalogSnapshot {
    let entries: Vec<_> = entries
        .iter()
        .map(|(manifest, enabled)| PluginConfigEntry {
            manifest: manifest.clone(),
            enabled: *enabled,
        })
        .collect();
    let source = CatalogSnapshot::from_entries(&root.join("config.toml"), &entries, generation);
    assert!(!source.has_errors(), "{source:?}");
    source
}

struct FixtureChild(std::process::Child);
impl Drop for FixtureChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn assert_disabled_without_borrowing(disabled: &PluginHealth) {
    assert!(!disabled.enabled);
    assert!(disabled.version.value.is_none());
    assert!(disabled.frontend_version.value.is_none());
    assert_eq!(disabled.package_version.value.as_deref(), Some("1.0.0"));
    assert!(disabled.contributions.is_empty());
    assert!(disabled.retained_contributions.is_empty());
    assert!(disabled.ui.is_empty());
    assert!(disabled.retained_ui.is_empty());
    assert!(disabled.runtime.is_empty());
}

#[test]
fn disabled_revision_never_borrows_enabled_same_id_full_row_facts() {
    let tmp = tempfile::tempdir().unwrap();
    let body = format!("[ui]\nentry = 'ui.js'\ncontract = '0.2'\n{ACTION}{STARTUP}");
    let a = revision(&tmp.path().join("a"), "1.0.0", &body);
    let b = revision(&tmp.path().join("b"), "2.0.0", &body);
    let source = configured(tmp.path(), &[(a.clone(), false), (b.clone(), true)], 3);
    assert_eq!(source.manifests.len(), 1);
    let root_b = source.manifests[0].plugin_root.clone();
    let active = source
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    let active_ui = BTreeSet::from(["test.health".into()]);
    let mut frontend = client(&source, &active, &active_ui);
    frontend.ui = UiSupport {
        supported: true,
        reason: "fixture confined UI owner".into(),
    };
    let facts: Vec<_> = [(a, "1.0.0"), (b, "2.0.0")]
        .into_iter()
        .map(|(manifest_path, version)| PackageFact {
            state: PackageState::Linked {
                root: manifest_path.parent().unwrap().canonicalize().unwrap(),
            },
            manifest_path,
            plugin_id: Some("test.health".into()),
            version: Some(version.into()),
            reason: "fixture package owner verified this exact developer link".into(),
        })
        .collect();
    let packages = PackageObservation {
        observer: "fixture-package",
        generation: Some(4),
        facts: &facts,
    };
    let child = FixtureChild(
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap(),
    );
    let pid = i32::try_from(child.0.id()).unwrap();
    let socket = tmp.path().join("scope.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let mut server = server_report(&source, &socket);
    server.entries[0].pid = Some(pid);
    let report = project_health(
        &source,
        Some(&packages),
        Some(&frontend),
        Some(&Observation::Current(Box::new(server))),
    )
    .unwrap();
    assert_disabled_without_borrowing(&report.plugins[0]);
    let enabled = &report.plugins[1];
    assert_eq!(enabled.version.value.as_deref(), Some("2.0.0"));
    assert_eq!(enabled.frontend_version.value.as_deref(), Some("2.0.0"));
    assert_eq!(enabled.package_version.value.as_deref(), Some("2.0.0"));
    assert_eq!(enabled.contributions.len(), 1);
    assert_eq!(enabled.contributions[0].plugin_root, root_b);
    assert_eq!(
        enabled.contributions[0].activation.value,
        Some(ContributionState::Active)
    );
    assert_eq!(enabled.ui[0].plugin_root, root_b);
    assert_eq!(
        enabled.ui[0].activation.value,
        Some(ContributionState::Active)
    );
    assert_eq!(enabled.runtime.len(), 1);
    assert_eq!(
        enabled.runtime[0].activation.value,
        Some(ActivationStatus::Running)
    );
    assert_eq!(enabled.runtime[0].observed.as_ref().unwrap().pid, Some(pid));
    assert_eq!(
        enabled.runtime[0].observed.as_ref().unwrap().plugin_root,
        root_b
    );
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}

#[test]
fn retained_rows_and_overrides_are_bound_to_old_path_declaration_and_root() {
    let tmp = tempfile::tempdir().unwrap();
    let a = revision(
        &tmp.path().join("a"),
        "1.0.0",
        "[ui]\nentry = 'ui.js'\ncontract = '0.2'\n[[widgets]]\nid = 'main'\nkind = 'exec'\ncommand = 'old-command'\n",
    );
    let b = revision(
        &tmp.path().join("b"),
        "2.0.0",
        "[ui]\nentry = 'ui.js'\ncontract = '0.2'\ncapabilities = ['panes.read']\n[[widgets]]\nid = 'main'\nkind = 'text'\nvalue = 'replacement'\n",
    );
    let installed = configured(tmp.path(), &[(a.clone(), true), (b.clone(), false)], 1);
    let current = configured(tmp.path(), &[(a, false), (b, true)], 2);
    let active = BTreeSet::new();
    let active_ui = BTreeSet::new();
    let overrides = [ContributionOverride {
        id: installed.entries[0].id.clone(),
        support: ContributionSupport::Unsupported,
        state: None,
        reason: "old exec variant unsupported".into(),
    }];
    let ui_overrides = [UiOverride {
        plugin_id: "test.health".into(),
        support: ContributionSupport::Unsupported,
        state: None,
        reason: "old script exception".into(),
    }];
    let mut frontend = client(&installed, &active, &active_ui);
    frontend.supported_kinds = &[ContributionKind::Widget];
    frontend.overrides = &overrides;
    frontend.ui_overrides = &ui_overrides;
    frontend.ui = UiSupport {
        supported: true,
        reason: "confined tier implemented".into(),
    };
    let report = project_health(&current, None, Some(&frontend), None).unwrap();
    let old = &report.plugins[0];
    assert!(old.contributions.is_empty());
    assert!(old.version.value.is_none());
    assert_eq!(old.frontend_version.value.as_deref(), Some("1.0.0"));
    assert_eq!(old.retained_contributions.len(), 1);
    assert_eq!(
        old.retained_contributions[0].plugin_root,
        installed.manifests[0].plugin_root
    );
    assert_eq!(
        old.retained_contributions[0].supported.value,
        Some(ContributionSupport::Unsupported)
    );
    assert!(
        old.retained_contributions[0]
            .supported
            .reason
            .contains("old exec")
    );
    assert_eq!(old.retained_ui.len(), 1);
    assert_eq!(
        old.retained_ui[0].supported.value,
        Some(ContributionSupport::Unsupported)
    );
    let new = &report.plugins[1];
    assert_eq!(new.version.value.as_deref(), Some("2.0.0"));
    assert!(new.frontend_version.value.is_none());
    assert_eq!(new.contributions.len(), 1);
    assert_eq!(
        new.contributions[0].plugin_root,
        current.manifests[0].plugin_root
    );
    assert_eq!(
        new.contributions[0].supported.value,
        Some(ContributionSupport::Supported)
    );
    assert!(!new.contributions[0].supported.reason.contains("old exec"));
    assert_eq!(
        new.contributions[0].activation.value,
        Some(ContributionState::Inactive)
    );
    assert_eq!(
        new.ui[0].supported.value,
        Some(ContributionSupport::Supported)
    );
    assert_eq!(
        new.ui[0].activation.value,
        Some(ContributionState::Inactive)
    );
    assert!(new.retained_contributions.is_empty());
    assert!(new.retained_ui.is_empty());
}

#[test]
fn missing_canonical_metadata_does_not_borrow_or_infer_current_declarations() {
    let tmp = tempfile::tempdir().unwrap();
    let mut source = catalog(tmp.path(), &format!("{ACTION}{STARTUP}"), 3);
    source.manifests.clear();
    let report = project_health(&source, None, None, None).unwrap();
    assert!(report.plugins[0].version.value.is_none());
    assert!(report.plugins[0].contributions.is_empty());
    assert!(report.plugins[0].ui.is_empty());
    assert!(report.plugins[0].runtime.is_empty());
}

#[test]
fn same_root_declaration_under_another_configured_path_is_retained_not_borrowed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = revision(&tmp.path().join("code"), "1.0.0", ACTION);
    let alias = tmp.path().join("alias.toml");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let installed = configured(tmp.path(), &[(path.clone(), true)], 1);
    let current = configured(tmp.path(), &[(alias, true)], 2);
    assert_eq!(
        installed.manifests[0].plugin_root,
        current.manifests[0].plugin_root
    );
    let active = BTreeSet::from([installed.entries[0].id.clone()]);
    let active_ui = BTreeSet::new();
    let frontend = client(&installed, &active, &active_ui);
    let report = project_health(&current, None, Some(&frontend), None).unwrap();
    assert_eq!(
        report.plugins[0].contributions[0].activation.value,
        Some(ContributionState::Inactive)
    );
    assert!(report.plugins[0].frontend_version.value.is_none());
    let retained = report
        .plugins
        .iter()
        .find(|row| row.manifest_path == path)
        .unwrap();
    assert!(!retained.configured);
    assert_eq!(retained.frontend_version.value.as_deref(), Some("1.0.0"));
    assert_eq!(
        retained.retained_contributions[0].activation.value,
        Some(ContributionState::Active)
    );
}

#[test]
fn retained_same_root_manifest_cannot_borrow_new_runtime_declarations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("code");
    let event = "[[events]]\nid = 'notify'\ntitle = 'Notify'\non = 'pane-exit'\ncommand = ['/bin/sleep', '30']\n";
    let path = revision(&root, "1.0.0", &format!("{STARTUP}{event}"));
    let old = root.join("old.toml");
    std::fs::rename(path, &old).unwrap();
    let installed = configured(tmp.path(), &[(old.clone(), true)], 1);
    let path = revision(
        &root,
        "2.0.0",
        &format!("{STARTUP}{event}").replace("'30'", "'60'"),
    );
    let new = root.join("new.toml");
    std::fs::rename(path, &new).unwrap();
    let current = configured(tmp.path(), &[(new, true)], 2);
    assert_eq!(
        installed.manifests[0].plugin_root,
        current.manifests[0].plugin_root
    );
    assert_ne!(installed.manifests[0].startup, current.manifests[0].startup);
    let active = BTreeSet::new();
    let active_ui = BTreeSet::new();
    let frontend = client(&installed, &active, &active_ui);
    let child = FixtureChild(
        std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap(),
    );
    let pid = i32::try_from(child.0.id()).unwrap();
    let socket = tmp.path().join("runtime.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let mut server = server_report(&current, &socket);
    server.entries[0].pid = Some(pid);
    server.entries.push(EntryObservation {
        plugin_id: "test.health".into(),
        entry_id: "notify".into(),
        kind: "event".into(),
        plugin_root: current.manifests[0].plugin_root.clone(),
        status: ActivationStatus::Active,
        pid: None,
        retry_after_ms: None,
        reason: "fixture current hook owner".into(),
    });
    let observed = Observation::Current(Box::new(server));
    let report = project_health(&current, None, Some(&frontend), Some(&observed)).unwrap();
    let new = &report.plugins[0];
    assert_eq!(
        new.runtime[0].activation.value,
        Some(ActivationStatus::Running)
    );
    assert_eq!(new.runtime[0].observed.as_ref().unwrap().pid, Some(pid));
    assert_eq!(
        new.runtime[1].activation.value,
        Some(ActivationStatus::Active)
    );
    let old = report
        .plugins
        .iter()
        .find(|row| row.manifest_path == old)
        .unwrap();
    assert!(!old.configured);
    assert_eq!(old.runtime.len(), 2);
    assert!(
        old.runtime
            .iter()
            .all(|entry| entry.activation.value.is_none() && entry.observed.is_none())
    );
    let original = &report.server.value.as_ref().unwrap().entries;
    assert_eq!(original.len(), 2);
    assert_eq!(original[0].pid, Some(pid));
}

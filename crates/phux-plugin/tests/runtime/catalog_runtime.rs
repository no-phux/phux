use phux_config::plugin::{ActionProtocol, PluginConfigEntry};
use phux_plugin::catalog::{
    CatalogSnapshot, CatalogStatus, Contribution, ContributionId, ContributionKind,
};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn manifest(root: &Path, folder: &str, id: &str, declarations: &str) -> PathBuf {
    let directory = root.join(folder);
    std::fs::create_dir_all(directory.join("theme")).expect("theme directory");
    let mut colors = String::new();
    for index in 0..16 {
        writeln!(colors, "color{index} = '#112233'").expect("color fixture");
    }
    std::fs::write(directory.join("theme/colors.toml"), colors).expect("theme palette");
    let path = directory.join("phux-plugin.toml");
    std::fs::write(&path, format!("id = {id:?}\nname = 'Test'\nversion = '0.1.0'\nmin_phux_version = '0.0.2'\n{declarations}")).expect("manifest");
    path
}

const fn entry(path: PathBuf) -> PluginConfigEntry {
    PluginConfigEntry {
        manifest: path,
        enabled: true,
    }
}

const ACTION: &str = r#"
[[actions]]
id = "pick"
title = "Pick"
command = ["true"]
protocol = "stdio-v1"
capabilities = ["client.pick"]
shortcut = "Alt+CTRL+f"
keys = "g f"
"#;

#[test]
fn one_catalog_preserves_all_contribution_types_and_legacy_ui_identity() {
    let directory = tempfile::tempdir().expect("temp");
    let declarations = format!(
        r#"{ACTION}
[[panes]]
id = "sidecar"
title = "Sidecar"
command = ["cat"]
[[profiles]]
id = "work"
title = "Work"
actions = ["pick"]
[[links]]
id = "edit"
title = "Edit"
schemes = ["edit"]
command = ["true"]
[[sidebar]]
id = "agents"
title = "Agents"
format = "{{window}}"
[[widgets]]
id = "notice"
kind = "text"
value = "Ready"
[[themes]]
name = "test-theme"
path = "theme"
[[agents]]
id = "agent"
label = "Agent"
[ui]
entry = "ui.js"
contract = "0.2"
capabilities = ["panes.read"]
"#
    );
    let path = manifest(directory.path(), "all", "test.all", &declarations);
    std::fs::write(
        path.parent().expect("parent").join("ui.js"),
        "export default {};",
    )
    .expect("ui");
    let catalog =
        CatalogSnapshot::from_entries(&directory.path().join("config.toml"), &[entry(path)], 42);
    assert!(!catalog.has_errors(), "{catalog:?}");
    assert_eq!(catalog.generation, 42);
    assert_eq!(catalog.rows[0].status, CatalogStatus::Ready);
    assert_eq!(catalog.entries.len(), 8);
    assert!(matches!(
        catalog.entries[0].contribution,
        Contribution::Action(_)
    ));
    assert!(matches!(
        catalog.entries[1].contribution,
        Contribution::Pane(_)
    ));
    assert!(
        catalog
            .entries
            .iter()
            .all(|entry| entry.id.plugin == "test.all")
    );
    assert_eq!(
        catalog.manifests[0]
            .ui
            .as_ref()
            .expect("legacy ui")
            .contract,
        "0.2"
    );
    let (_, action) = catalog
        .action("test.all", "pick")
        .expect("qualified action");
    assert_eq!(action.protocol, ActionProtocol::StdioV1);
    assert_eq!(action.keys.as_deref(), Some("g f"));
    assert_eq!(action.shortcut.as_deref(), Some("ctrl+alt+f"));
}

#[test]
fn invalid_and_missing_configured_rows_are_visible_and_generations_are_immutable() {
    let directory = tempfile::tempdir().expect("temp");
    let path = manifest(directory.path(), "valid", "test.valid", ACTION);
    let config = directory.path().join("config.toml");
    let old = CatalogSnapshot::from_entries(&config, &[entry(path.clone())], 1);
    std::fs::write(&path, "invalid TOML!").expect("invalid replacement");
    let rejected = CatalogSnapshot::from_entries(
        &config,
        &[entry(path), entry(directory.path().join("missing.toml"))],
        2,
    );
    assert!(rejected.has_errors());
    assert_eq!(rejected.rows.len(), 2);
    assert!(
        rejected
            .rows
            .iter()
            .all(|row| row.status == CatalogStatus::Invalid && !row.diagnostics.is_empty())
    );
    assert_eq!(old.generation, 1);
    assert!(
        old.action("test.valid", "pick").is_some(),
        "working generation retained independently"
    );
}

#[test]
fn duplicate_plugin_identities_refuse_all_claimants_and_platform_filtering_is_deterministic() {
    let directory = tempfile::tempdir().expect("temp");
    let a = manifest(directory.path(), "a", "test.same", ACTION);
    let b = manifest(directory.path(), "b", "test.same", ACTION);
    let unsupported = manifest(
        directory.path(),
        "unsupported",
        "test.unsupported",
        "platforms = []\n",
    );
    let local = manifest(
        directory.path(),
        "local",
        "test.local",
        &format!(
            "{ACTION}\n[[panes]]\nid = 'hidden'\ntitle = 'Hidden'\ncommand = ['true']\nplatforms = []\n"
        ),
    );
    let disabled = PluginConfigEntry {
        manifest: manifest(directory.path(), "disabled", "test.disabled", ACTION),
        enabled: false,
    };
    let entries = [
        entry(a),
        entry(b),
        entry(unsupported),
        entry(local),
        disabled,
    ];
    let config = directory.path().join("config.toml");
    let first = CatalogSnapshot::from_entries(&config, &entries, 7);
    let second = CatalogSnapshot::from_entries(&config, &entries, 7);
    assert_eq!(first, second);
    assert_eq!(
        first.rows.iter().map(|row| row.status).collect::<Vec<_>>(),
        [
            CatalogStatus::Conflict,
            CatalogStatus::Conflict,
            CatalogStatus::Unsupported,
            CatalogStatus::Ready,
            CatalogStatus::Disabled
        ]
    );
    assert!(first.action("test.same", "pick").is_none());
    assert_eq!(first.entries.len(), 1);
    assert!(
        first.rows[3]
            .diagnostics
            .iter()
            .any(|reason| reason.contains("hidden"))
    );
}

#[test]
fn portable_shortcuts_share_first_wins_diagnostics_and_user_override_semantics() {
    let directory = tempfile::tempdir().expect("temp");
    let a = manifest(directory.path(), "a", "test.a", ACTION);
    let b = manifest(directory.path(), "b", "test.b", ACTION);
    let catalog = CatalogSnapshot::from_entries(
        &directory.path().join("config.toml"),
        &[entry(a), entry(b)],
        1,
    );
    let shortcuts = catalog.effective_shortcuts(&BTreeSet::new());
    assert_eq!(shortcuts.len(), 1);
    assert_eq!(shortcuts[0].action.plugin, "test.a");
    assert!(catalog.rows[1].diagnostics[0].contains("conflicts"));
    assert!(
        catalog
            .effective_shortcuts(&BTreeSet::from(["ctrl+alt+f".into()]))
            .is_empty()
    );
}

#[test]
fn unknown_protocol_capability_duplicate_capability_and_invalid_shortcut_are_rejected() {
    let directory = tempfile::tempdir().expect("temp");
    for (index, invalid) in [
        ACTION.replace("stdio-v1", "stdio-v2"),
        ACTION.replace("client.pick", "client.admin"),
        ACTION.replace("[\"client.pick\"]", "[\"client.pick\", \"client.pick\"]"),
        ACTION.replace("Alt+CTRL+f", "ctrl+ctrl+f"),
        ACTION.replace("protocol = \"stdio-v1\"", ""),
    ]
    .iter()
    .enumerate()
    {
        let path = manifest(
            directory.path(),
            &format!("invalid-{index}"),
            "test.invalid",
            invalid,
        );
        assert!(
            phux_config::plugin::load_plugin_manifest(&path).is_err(),
            "accepted {invalid}"
        );
    }
}

#[test]
fn invalid_widget_and_theme_entries_are_diagnosed_not_advertised_as_live_contributions() {
    let directory = tempfile::tempdir().expect("temp");
    let declarations = format!(
        "{ACTION}\n[[widgets]]\nid = 'broken'\nkind = 'text'\ntext = 'wrong option'\n[[themes]]\nname = 'broken-theme'\npath = 'theme'\n"
    );
    let path = manifest(
        directory.path(),
        "invalid-presentation",
        "test.invalid",
        &declarations,
    );
    std::fs::write(
        path.parent().expect("root").join("theme/colors.toml"),
        "background = '#112233'\n",
    )
    .expect("incomplete palette");
    let catalog =
        CatalogSnapshot::from_entries(&directory.path().join("config.toml"), &[entry(path)], 8);
    assert!(
        catalog.has_errors(),
        "invalid replacement must retain working generation"
    );
    assert_eq!(catalog.rows[0].invalid_contributions.len(), 2);
    assert!(
        catalog.rows[0]
            .diagnostics
            .iter()
            .any(|message| message.contains("invalid widget"))
    );
    assert!(
        catalog.rows[0]
            .diagnostics
            .iter()
            .any(|message| message.contains("invalid theme"))
    );
    assert_eq!(
        catalog.entries.len(),
        1,
        "only the valid action is normalized"
    );
}

#[test]
fn identity_paths_are_injective_case_safe_and_never_escape_instance_state() {
    let root = Path::new("/private/test-instance");
    let ids = ["A", "a", "a:b", "a_b", "a/b", "..", "é", "id-61"];
    let paths: BTreeSet<_> = ids
        .iter()
        .map(|id| phux_plugin::paths::plugin_state_dir(root, id))
        .collect();
    assert_eq!(paths.len(), ids.len());
    assert!(
        paths
            .iter()
            .all(|path| path.parent() == Some(root.join("plugin-state").as_path()))
    );
    assert_eq!(
        phux_plugin::paths::startup_state_dir(root, "test.a", "worker"),
        phux_plugin::startup_log::state_dir(root, "test.a", "worker")
    );
}

#[test]
fn equal_local_ids_across_kinds_are_valid_and_distinct() {
    let (directory, config) = super::support::fixture("exit 0");
    let manifest = directory.path().join("phux-plugin.toml");
    let mut source = std::fs::read_to_string(&manifest).expect("manifest");
    source.push_str("\n[[panes]]\nid = 'probe'\ntitle = 'Probe pane'\ncommand = ['cat']\n[[profiles]]\nid = 'probe'\ntitle = 'Probe profile'\nactions = ['probe']\n");
    std::fs::write(&manifest, source).expect("cross-kind fixture");
    let snapshot = CatalogSnapshot::load(&config, 1).expect("snapshot");
    assert!(!snapshot.has_errors());
    let identities: BTreeSet<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(identities.len(), snapshot.entries.len());
    assert!(identities.contains(&ContributionId::action("test.stdio", "probe")));
    assert!(identities.contains(&ContributionId::new(
        ContributionKind::Pane,
        "test.stdio",
        "probe"
    )));
    assert!(identities.contains(&ContributionId::new(
        ContributionKind::Profile,
        "test.stdio",
        "probe"
    )));
}

#[tokio::test]
async fn profiles_with_platform_excluded_dependencies_are_not_advertised_or_copied() {
    let (directory, config) = super::support::fixture("exit 0");
    let manifest = directory.path().join("phux-plugin.toml");
    let mut source = std::fs::read_to_string(&manifest).expect("manifest");
    source.push_str(
        r#"
[[actions]]
id = "hidden"
title = "Hidden"
platforms = []
command = ["true"]
[[panes]]
id = "hidden"
title = "Hidden"
platforms = []
command = ["cat"]
[[profiles]]
id = "blocked"
title = "Blocked"
actions = ["hidden"]
[[profiles.panes]]
id = "role"
pane = "hidden"
role = "assistant"
[[profiles]]
id = "working"
title = "Working"
actions = ["probe"]
"#,
    );
    std::fs::write(&manifest, source).expect("platform fixture");
    let snapshot = CatalogSnapshot::load(&config, 2).expect("snapshot");
    assert!(
        !snapshot.has_errors(),
        "normal platform exclusions are availability, not corruption"
    );
    assert!(
        snapshot
            .entries
            .iter()
            .all(|entry| entry.id.local != "blocked" && entry.id.local != "hidden")
    );
    assert!(snapshot.entries.iter().any(|entry| matches!(&entry.contribution, Contribution::Profile(profile) if profile.id == "working")));
    assert!(snapshot.manifests[0].panes.is_empty());
    assert!(
        snapshot.manifests[0]
            .actions
            .iter()
            .all(|action| action.id != "hidden")
    );
    assert_eq!(snapshot.manifests[0].profiles.len(), 1);
    let row = &snapshot.rows[0];
    assert!(row.unavailable_contributions.contains(&ContributionId::new(
        ContributionKind::Profile,
        "test.stdio",
        "blocked"
    )));
    assert!(
        row.diagnostics
            .iter()
            .any(|reason| reason.contains("profile \"blocked\"")
                && reason.contains("action \"hidden\"")
                && reason.contains("pane \"hidden\""))
    );
    let mut invocation = super::support::request();
    invocation.action_id = "hidden".into();
    assert!(matches!(
        phux_plugin::run_configured_action(&config, &invocation).await,
        Err(phux_plugin::PluginActionError::UnsupportedPlatform)
    ));
}

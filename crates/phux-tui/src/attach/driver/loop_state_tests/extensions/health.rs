//! Actual native palette/key -> shared report -> native OSC52 copy, with no
//! fake dispatcher or manufactured package/server activation observations.
use super::*;
use base64::Engine as _;
use std::fmt::Write as _;
#[path = "health_registration.rs"]
mod registration;
use phux_plugin::{
    catalog::{CatalogStatus, ContributionKind},
    health::{ContributionState, ContributionSupport, HealthReport},
};

fn health_package() -> Package {
    let package = Package::new(vec![pick()]);
    let path = package.dir.path().join("phux-plugin.toml");
    let mut manifest = std::fs::read_to_string(&path).unwrap();
    manifest.push_str(
        r#"
[ui]
entry = "ui.js"
contract = "0.2"
capabilities = ["panes.read"]
[[agents]]
id = "board"
label = "Declared, not running"
state = "working"
[[links]]
id = "board"
title = "Manifest link"
schemes = ["https"]
command = ["true"]
[[widgets]]
id = "board"
kind = "text"
slot = "right"
value = "native-health-widget"
[[profiles]]
id = "board"
title = "Mixed native profile"
agents = ["board"]
panes = [{id = "role", pane = "board", role = "helper"}]
"#,
    );
    for index in 0..5 {
        writeln!(manifest, "[[sidebar]]\nid = \"side{index}\"\ntitle = \"Native section {index}\"\nformat = \"{{title}}\"\n").unwrap();
    }
    let name = format!(
        "tui-native-health-{}",
        package
            .dir
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_ascii_lowercase()
    );
    writeln!(manifest, "[[themes]]\nname = \"{name}\"\npath = \"theme\"").unwrap();
    std::fs::create_dir(package.dir.path().join("theme")).unwrap();
    std::fs::write(
        package.dir.path().join("theme/colors.toml"),
        "background = '#000000'\nforeground = '#ffffff'\nred = '#ff0000'\ngreen = '#00ff00'\nyellow = '#ffff00'\nblue = '#0000ff'\nmagenta = '#ff00ff'\ncyan = '#00ffff'\n",
    )
    .unwrap();
    std::fs::write(
        package.dir.path().join("ui.js"),
        "// TUI never instantiates this confined tier\n",
    )
    .unwrap();
    std::fs::write(path, manifest).unwrap();
    let config = std::fs::read_to_string(&package.config).unwrap();
    std::fs::write(
        &package.config,
        format!("[keybindings.global]\n\"C-M-h\" = \"extension-health\"\n{config}"),
    )
    .unwrap();
    package
}
async fn copy_report(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
    palette: bool,
) -> HealthReport {
    if palette {
        palette_find(state, client, out, "extensionshealth").await;
    } else {
        key(state, client, out, "C-M-h").await;
    }
    assert!(state.overlays.is_active());
    out.clear();
    // First real health row copies the COMPLETE common report, not display text.
    key(state, client, out, "Enter").await;
    let output = String::from_utf8_lossy(out);
    let encoded = output
        .rsplit_once("\x1b]52;c;")
        .expect("native clipboard effect")
        .1
        .split('\x07')
        .next()
        .unwrap();
    let json = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    serde_json::from_slice(&json).unwrap()
}
fn native_reload(state: &mut SessionLoop, path: &std::path::Path) -> bool {
    crate::attach::driver::config_ui::adopt_config_reload(
        &mut state.settings,
        &mut state.overlays,
        &mut state.sidebar_painter,
        path,
    )
}
fn registered(report: &HealthReport, kind: ContributionKind) -> usize {
    report
        .plugins
        .iter()
        .flat_map(|plugin| {
            plugin
                .contributions
                .iter()
                .chain(&plugin.retained_contributions)
        })
        .filter(|entry| {
            entry.id.kind == kind && entry.activation.value == Some(ContributionState::Active)
        })
        .count()
}

/// Real child launch from the retained declaration while disk stays invalid.
async fn prove_retained_child(state: &mut SessionLoop, client: &mut Connection, out: &mut Vec<u8>) {
    key(state, client, out, "C-M-f").await;
    drive(state, client, out, |state| state.overlays.asking()).await;
    key(state, client, out, "Escape").await;
    drive(state, client, out, |state| !state.plugin_sessions.busy()).await;
}

#[test]
fn portable_real_native_health_reports_registrations_rejection_and_independent_callers() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("health.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = health_package();
        let manifest = package.dir.path().join("phux-plugin.toml");
        let original_manifest = std::fs::read_to_string(&manifest).unwrap();
        let original_config = std::fs::read_to_string(&package.config).unwrap();
        let (mut first, mut first_client, mut first_out) = Box::pin(open(&socket)).await;
        let (mut second, mut second_client, mut second_out) = Box::pin(open(&socket)).await;
        package.install(&mut first);
        package.install(&mut second);
        let generation = first.settings.catalog.generation;
        let report = copy_report(&mut first, &mut first_client, &mut first_out, true).await;
        registration::assert_installed(&report, generation);

        std::fs::write(&manifest, "invalid = [manifest").unwrap();
        assert!(!native_reload(&mut first, &package.config));
        key(&mut first, &mut first_client, &mut first_out, "Escape").await;
        let rejected = copy_report(&mut first, &mut first_client, &mut first_out, false).await;
        let frontend = rejected.frontend.value.as_ref().unwrap();
        assert_eq!(frontend.generation, generation);
        assert!(!frontend.matches_configured_source && frontend.rejected.is_some());
        assert_eq!(rejected.plugins[0].catalog_status, CatalogStatus::Invalid);
        assert_eq!(registered(&rejected, ContributionKind::Action), 1);
        assert!(!rejected.plugins[0].retained_contributions.is_empty());
        assert_eq!(
            rejected.plugins[0].frontend_version.value.as_deref(),
            Some("0.1.0")
        );
        prove_retained_child(&mut first, &mut first_client, &mut first_out).await;
        let independent =
            copy_report(&mut second, &mut second_client, &mut second_out, false).await;
        assert!(
            independent
                .frontend
                .value
                .as_ref()
                .unwrap()
                .rejected
                .is_none()
        );
        assert_eq!(registered(&independent, ContributionKind::Action), 1);
        assert_ne!(independent.frontend.source, rejected.frontend.source);

        std::fs::write(&manifest, original_manifest).unwrap();
        let disabled = format!("{original_config}enabled = false\n");
        std::fs::write(
            &package.config,
            format!("{disabled}\n[[plugins]]\nmanifest = \"absent-plugin.toml\"\n"),
        )
        .unwrap();
        assert!(!native_reload(&mut first, &package.config));
        key(&mut first, &mut first_client, &mut first_out, "Escape").await;
        let failed = copy_report(&mut first, &mut first_client, &mut first_out, false).await;
        assert_eq!(
            failed.plugins.len(),
            2,
            "missing and disabled rows are never dropped"
        );
        assert!(
            !failed.plugins[0].enabled
                && failed.plugins[0].catalog_status == CatalogStatus::Disabled
        );
        assert_eq!(failed.plugins[1].catalog_status, CatalogStatus::Invalid);
        assert!(!failed.plugins[1].diagnostics.is_empty());
        assert_eq!(
            registered(&failed, ContributionKind::Action),
            1,
            "rejected disable retains THIS native registration"
        );
        std::fs::write(&package.config, disabled).unwrap();
        assert!(native_reload(&mut first, &package.config));
        let disabled = copy_report(&mut first, &mut first_client, &mut first_out, false).await;
        assert_eq!(
            disabled.frontend.value.as_ref().unwrap().generation,
            generation + 1
        );
        assert!(disabled.frontend.value.as_ref().unwrap().rejected.is_none());
        assert_eq!(registered(&disabled, ContributionKind::Action), 0);
        let still_installed =
            copy_report(&mut second, &mut second_client, &mut second_out, false).await;
        assert_eq!(
            registered(&still_installed, ContributionKind::Action),
            1,
            "never borrow another caller's registrations"
        );
        first.retire_extensions().await;
        second.retire_extensions().await;
        drop((first, second, first_client, second_client));
        join_after_shutdown(shutdown, server).await;
    });
}

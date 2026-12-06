use super::fixture::{Package, window};
use crate::features::plugins::health::observe;
#[cfg(feature = "plugin-ui")]
mod permission;
use phux_plugin::catalog::{ContributionId, ContributionKind};
use phux_plugin::health::{ContributionState, ContributionSupport};

pub(super) fn open(rt: &mut rune::Runtime<crate::desk::Desk>) {
    // Rune's command bit follows the platform primary modifier. The native
    // defaults are Cmd-P on macOS and Ctrl-Shift-P elsewhere.
    let event = rune::KeyEvent {
        key: rune::Key::Command('p'),
        mods: rune::Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            shift: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            ..Default::default()
        },
    };
    assert_eq!(
        crate::keys::shortcut(&event.key, event.mods, None),
        Some(crate::keys::Shortcut::Palette)
    );
    rt.key(event);
    rt.frame(0.016);
    assert!(rt.state.palette_open);
    super::key(rt, rune::Key::Text("Extension Diagnostics".into()));
    super::key(rt, rune::Key::Enter);
    assert!(rt.state.plugins.diagnostics_open);
    assert!(rt.find("extension-health-refresh").is_some());
}

#[test]
fn native_health_is_reachable_and_registration_is_not_a_running_child() {
    let package = Package::new(Vec::new());
    let (_, mut rt) = window();
    package.install(&mut rt);
    open(&mut rt);
    let capture = rt
        .state
        .plugins
        .health
        .capture
        .as_ref()
        .unwrap()
        .as_ref()
        .unwrap();
    assert_eq!(
        capture.report.frontend.value.as_ref().unwrap().generation,
        1
    );
    let plugin = &capture.report.plugins[0];
    assert!(
        plugin.package.value.is_none(),
        "readable paths are not package-owner evidence"
    );
    assert!(
        capture.report.server.value.is_none(),
        "HELLO without authenticated peer PID is not activation evidence"
    );
    let action = plugin
        .contributions
        .iter()
        .find(|c| c.id == ContributionId::action("proof.rune", "dialogue"))
        .unwrap();
    assert_eq!(action.activation.value, Some(ContributionState::Active));
    assert!(
        !package.dir.path().join("hello.json").exists(),
        "health must not launch a command to infer registration"
    );
    super::click(&mut rt, "extension-health-plugin-0");
    assert!(rt.find("extension-health-details").is_some());
    super::key(&mut rt, rune::Key::Escape);
    assert!(!rt.state.plugins.diagnostics_open);
}

#[test]
fn native_health_complete_set_uses_real_collections_and_preserves_unsupported_kinds() {
    let package = Package::new(Vec::new());
    let path = package.dir.path().join("phux-plugin.toml");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n[[widgets]]\nid='plain'\nkind='text'\nvalue='registered'\n[[widgets]]\nid='clock'\nkind='time'\n[[agents]]\nid='observer'\nlabel='Observer'\n");
    std::fs::write(path, text).unwrap();
    let (_, mut rt) = window();
    package.install(&mut rt);
    rt.state.plugins.actions.catalog.clear(); // actual launch/action collection removed
    let capture = observe(&rt.state).unwrap();
    let entries = &capture.report.plugins[0].contributions;
    let entry = |kind, local| {
        entries
            .iter()
            .find(|e| e.id == ContributionId::new(kind, "proof.rune", local))
            .unwrap()
    };
    assert_eq!(
        entry(ContributionKind::Action, "dialogue").activation.value,
        Some(ContributionState::Inactive)
    );
    assert_eq!(
        entry(ContributionKind::Widget, "plain").activation.value,
        Some(ContributionState::Active)
    );
    for (kind, local) in [
        (ContributionKind::Widget, "clock"),
        (ContributionKind::Agent, "observer"),
    ] {
        assert_eq!(
            entry(kind, local).supported.value,
            Some(ContributionSupport::Unsupported)
        );
        assert_eq!(
            entry(kind, local).activation.value,
            Some(ContributionState::Inactive)
        );
    }
}

#[test]
fn native_health_keeps_actual_frontend_when_rejected_intent_removes_its_package() {
    let package = Package::new(Vec::new());
    let (_, mut rt) = window();
    package.install(&mut rt);
    let config = package.dir.path().join("config.toml");
    std::fs::write(&config, "[[plugins]]\nmanifest='missing.toml'\n").unwrap();
    let loaded = crate::features::plugins::catalog::Loaded::read(&config, 2).unwrap();
    rt.state.install_action_catalog(Ok(loaded));
    let capture = observe(&rt.state).unwrap();
    let frontend = capture.report.frontend.value.as_ref().unwrap();
    assert_eq!(frontend.generation, 1);
    assert!(!frontend.matches_configured_source);
    assert!(frontend.rejected.is_some());
    let missing = capture
        .report
        .plugins
        .iter()
        .find(|p| p.configured)
        .unwrap();
    assert_eq!(missing.validation.value, Some(false));
    let retained = capture
        .report
        .plugins
        .iter()
        .find(|p| !p.configured)
        .unwrap();
    assert_eq!(retained.plugin_id.as_deref(), Some("proof.rune"));
    assert!(
        retained
            .retained_contributions
            .iter()
            .any(|c| c.activation.value == Some(ContributionState::Active))
    );
    assert_eq!(retained.frontend_version.value.as_deref(), Some("1.0.0"));
}

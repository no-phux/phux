//! Real snapshot loader, permission buttons and actual confined script VM.
use super::super::fixture::until;
use super::{Package, observe, window};
use phux_plugin::health::{ContributionState, ContributionSupport};

fn package() -> Package {
    let package = Package::new(Vec::new());
    let manifest = package.dir.path().join("phux-plugin.toml");
    let mut text = std::fs::read_to_string(&manifest).unwrap();
    text.push_str("\n[ui]\nentry='ui.js'\ncontract='0.2'\ncapabilities=[]\n");
    std::fs::write(manifest, text).unwrap();
    std::fs::write(package.dir.path().join("ui.js"), "const plugin = require('@phux/plugin'); const ui = require('@phux/ui'); module.exports = plugin.define(ctx => { ctx.AddStatusItem({id:'health-proof',render(){return ui.text('health proof');}}); });").unwrap();
    package
}

fn enabled(package: &Package) -> rune::Runtime<crate::desk::Desk> {
    let (_, mut rt) = window();
    rt.state.features.plugin_ui = crate::features::plugins::ui::PluginUi::with_memory_preferences();
    package.install(&mut rt);
    rt.state
        .labs
        .flags
        .insert(phux_config_core::labs::PLUGIN_UI.into(), true);
    until(&mut rt, |d| !d.features.plugin_ui.asking.is_empty());
    rt
}

#[test]
fn native_health_confined_ui_distinguishes_lab_off_pending_granted_and_denied() {
    let package = package();
    let (_, mut off) = window();
    package.install(&mut off);
    let capture = observe(&off.state).unwrap();
    assert_eq!(
        capture.report.plugins[0].ui[0].supported.value,
        Some(ContributionSupport::Unsupported)
    );
    assert_eq!(
        capture.report.plugins[0].ui[0].activation.value,
        Some(ContributionState::Inactive)
    );
    let mut rt = enabled(&package);
    let pending = observe(&rt.state).unwrap();
    assert_eq!(
        pending.report.plugins[0].ui[0].activation.value,
        Some(ContributionState::Inactive)
    );
    assert!(pending.ui_notes[0].1.contains("approval pending"));
    super::super::click(&mut rt, "plugin-ui-allow");
    let active = observe(&rt.state).unwrap();
    assert_eq!(
        active.report.plugins[0].ui[0].activation.value,
        Some(ContributionState::Active)
    );
    assert_eq!(rt.state.features.plugin_ui.running.len(), 1);
    assert!(active.ui_notes[0].1.contains("admitted script instance"));
    let mut declined = enabled(&package);
    super::super::key(&mut declined, rune::Key::Escape);
    let denied = observe(&declined.state).unwrap();
    assert_eq!(
        denied.report.plugins[0].ui[0].activation.value,
        Some(ContributionState::Inactive)
    );
    assert!(denied.ui_notes[0].1.contains("denied"));
}

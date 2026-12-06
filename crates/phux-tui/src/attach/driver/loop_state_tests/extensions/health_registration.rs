//! Assertions over actual native registrations, not running-child claims.
use super::*;

pub(super) fn assert_installed(report: &HealthReport, generation: u64) {
    assert_eq!(
        report.frontend.value.as_ref().unwrap().generation,
        generation
    );
    assert!(
        report
            .frontend
            .value
            .as_ref()
            .unwrap()
            .matches_configured_source
    );
    assert_eq!(
        report.plugins.len(),
        1,
        "Lua compatibility is not another package identity"
    );
    let plugin = &report.plugins[0];
    assert!(plugin.package.value.is_none() && report.server.value.is_none());
    assert_eq!(registered(report, ContributionKind::Action), 1);
    assert_eq!(registered(report, ContributionKind::Pane), 1);
    assert_eq!(registered(report, ContributionKind::Widget), 1);
    assert_eq!(registered(report, ContributionKind::Theme), 1);
    assert_eq!(
        registered(report, ContributionKind::Sidebar),
        4,
        "actual native cap, not all catalog entries"
    );
    assert_eq!(registered(report, ContributionKind::Agent), 0);
    assert_eq!(registered(report, ContributionKind::Link), 0);
    assert!(
        plugin
            .contributions
            .iter()
            .any(|entry| entry.id.kind == ContributionKind::Profile
                && entry.supported.value == Some(ContributionSupport::Partial))
    );
    assert_eq!(
        plugin.ui[0].supported.value,
        Some(ContributionSupport::Unsupported)
    );
    assert_eq!(
        plugin.ui[0].supported.reason,
        "TUI has no confined JavaScript tier"
    );
    assert_eq!(
        plugin.ui[0].activation.value,
        Some(ContributionState::Inactive)
    );
}

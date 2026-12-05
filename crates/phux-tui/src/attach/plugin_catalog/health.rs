//! Observe this calling attach, then use the ONE shared health projection.
use crate::attach::{Dial, connection::Connection, input_dispatch::DispatchCtx};
use phux_config::plugin::Capability;
use phux_plugin::catalog::ContributionKind;
use phux_plugin::health::{
    ContributionOverride, ContributionState, ContributionSupport, FrontendObservation,
    HealthReport, HealthReportError, UiSupport, project_health,
};

pub(in crate::attach) fn report(
    ctx: &DispatchCtx<'_>,
    conn: &Connection,
) -> Result<HealthReport, HealthReportError> {
    let local = matches!(ctx.control_dial, Some(Dial::Uds(_)));
    let mut registered = ctx.plugin_health.registered.clone();
    let mut overrides = ctx.plugin_health.overrides.clone();
    if !local {
        remote_exceptions(ctx, &mut registered, &mut overrides);
    }
    let capabilities = supported_capabilities(conn, local);
    let incarnation = format!(
        "tui pid={} client={:?} hello={:?}",
        std::process::id(),
        ctx.own_client_id,
        conn.server_id()
    );
    let active_ui = std::collections::BTreeSet::new();
    let frontend = FrontendObservation {
        adapter: "tui",
        incarnation: &incarnation,
        catalog: ctx.plugin_catalog,
        supported_kinds: crate::settings::health::SUPPORTED_KINDS,
        capabilities: &capabilities,
        active: &registered,
        overrides: &overrides,
        ui: UiSupport {
            supported: false,
            reason: "TUI has no confined JavaScript tier".into(),
        },
        ui_overrides: &[],
        active_ui: &active_ui,
        rejected: ctx.plugin_health.rejected.as_deref(),
    };
    let server = observe_server(ctx, conn);
    // No package-owner lock/content observation is held by this attach. A
    // readable manifest/directory is NOT evidence of installed provenance.
    project_health(
        &ctx.plugin_health.configured,
        None,
        Some(&frontend),
        server.as_ref(),
    )
}
fn supported_capabilities(conn: &Connection, local: bool) -> Vec<Capability> {
    use phux_protocol::ServerFeatureExt;
    crate::attach::plugin_session::CAPABILITIES
        .iter()
        .copied()
        .filter(|capability| match capability {
            Capability::PathsRead => conn
                .server_features_ext()
                .contains(ServerFeatureExt::PathQuery),
            Capability::PanesOpen | Capability::PanesClose => local,
            _ => true,
        })
        .collect()
}
fn remote_exceptions(
    ctx: &DispatchCtx<'_>,
    registered: &mut std::collections::BTreeSet<phux_plugin::catalog::ContributionId>,
    overrides: &mut Vec<ContributionOverride>,
) {
    registered.retain(|id| !matches!(id.kind, ContributionKind::Pane | ContributionKind::Profile));
    overrides.retain(|fact| {
        !matches!(
            fact.id.kind,
            ContributionKind::Pane | ContributionKind::Profile
        )
    });
    overrides.extend(ctx.plugin_catalog.entries.iter().filter(|entry| matches!(entry.id.kind, ContributionKind::Pane | ContributionKind::Profile)).map(|entry| ContributionOverride {
        id: entry.id.clone(), support: ContributionSupport::Unsupported,
        state: Some(ContributionState::Inactive),
        reason: "Remote primary has no executable mapping for this local plugin package; pane/profile launch is not registered for this route".into(),
    }));
}
fn observe_server(
    ctx: &DispatchCtx<'_>,
    conn: &Connection,
) -> Option<phux_plugin::activation::Observation> {
    let Some(Dial::Uds(socket)) = ctx.control_dial else {
        return None;
    };
    let server_incarnation = conn.server_id()?;
    let peer_pid = conn.peer_pid()?;
    let live = phux_plugin::activation::LiveObserver {
        socket,
        server_incarnation,
        peer_pid: Some(peer_pid),
        source: &ctx.plugin_health.configured,
    };
    Some(phux_plugin::activation::read_observation(
        &phux_config::instance::state_dir(),
        Some(&live),
    ))
}

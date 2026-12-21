//! Host interpretation and registration of an admitted Terminal activation.
use crate::runtime::apps::terminal;
use crate::state::{ActivationToken, SharedState};
use tokio_util::sync::CancellationToken;

pub(crate) fn execute_terminal(
    state: &SharedState,
    resource: phux_core::ids::ResourceId,
    activation: ActivationToken,
    spec: &phux_core::TerminalLaunch,
    root_token: &CancellationToken,
) -> Result<(), String> {
    let (scrollback, cmd, dims) = state.with_mut(|s| {
        let cmd = s
            .config()
            .attach_create_seeds_pty
            .then(|| terminal::launch::spec_command(s, spec));
        let wire = s.idspace.intern_resource(resource);
        crate::runtime::commands::terminal::set_agent_session(
            s,
            wire.clone(),
            spec.restore.clone(),
        );
        terminal::notify_mode::install(s, &wire, spec);
        terminal::parent::install(s, &wire, spec);
        let dims = s
            .registry()
            .session_of(resource)
            .and_then(|session| s.view_spawn_dims(session))
            .or(spec.size)
            .unwrap_or(crate::state::HEADLESS_TERMINAL_DIMS);
        if let Some(pane) = s.registry_mut().terminal_mut(resource) {
            pane.dims = dims;
        }
        (s.config().scrollback, cmd, dims)
    });
    let cmd = cmd.map(|mut cmd| {
        state.with_mut(|s| {
            let _ = crate::runtime::commands::terminal::register_pty_command(s, resource, &mut cmd);
        });
        cmd
    });
    crate::runtime::commands::terminal::launch_pane_actor_with_failure_policy(
        state,
        resource,
        activation,
        cmd,
        dims,
        scrollback,
        root_token,
        None,
        crate::runtime::commands::SpawnAttribution::default(),
        true,
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

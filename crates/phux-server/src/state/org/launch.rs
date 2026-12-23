//! Host interpretation and registration of an admitted Terminal activation.
use crate::runtime::apps::terminal;
use crate::state::{ActivationToken, SharedState};
use tokio_util::sync::CancellationToken;

/// The grid `spec`'s creator asked for, for the Terminal's first start
/// only. It is the size of the window that made it; a relaunch or a restore
/// runs long after that window may be gone, so a later activation falls
/// back to the host's own choice.
fn first_start_size(
    spec: &phux_core::TerminalLaunch,
    activation: phux_core::ActivationId,
) -> Option<(u16, u16)> {
    spec.size
        .filter(|_| activation == phux_core::ActivationId::FIRST)
}

pub(crate) fn execute_terminal(
    state: &SharedState,
    resource: phux_core::ids::ResourceId,
    activation: ActivationToken,
    spec: &phux_core::TerminalLaunch,
    root_token: &CancellationToken,
    retain_secs: Option<u32>,
) -> Result<(), String> {
    let (scrollback, cmd, dims, retain_secs) = state.with_mut(|s| {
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
            .or_else(|| first_start_size(spec, activation.activation))
            .unwrap_or(crate::state::HEADLESS_TERMINAL_DIMS);
        if let Some(pane) = s.registry_mut().terminal_mut(resource) {
            pane.dims = dims;
        }
        // ADR-0124: a requested retention is capped as a spawn's is.
        let retain_secs = retain_secs.and_then(|secs| s.config().retain.resolve(Some(secs)));
        (s.config().scrollback, cmd, dims, retain_secs)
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
        crate::runtime::commands::SpawnAttribution {
            retain_secs,
            ..Default::default()
        },
        true,
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::first_start_size;

    #[test]
    fn the_creators_size_seeds_only_the_first_start() {
        let sized = phux_core::TerminalLaunch {
            size: Some((213, 57)),
            ..phux_core::TerminalLaunch::default()
        };
        let first = phux_core::ActivationId::FIRST;
        assert_eq!(first_start_size(&sized, first), Some((213, 57)));
        let relaunch = first.next();
        assert_eq!(
            first_start_size(&sized, relaunch),
            None,
            "a relaunch does not start at a window long gone"
        );
        let plain = phux_core::TerminalLaunch::default();
        assert_eq!(first_start_size(&plain, first), None);
    }
}

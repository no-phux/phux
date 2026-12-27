//! Session seeding and PTY-backed pane spawns.

#[cfg(test)]
mod composition_tests {
    use super::*;

    #[test]
    fn the_host_never_supplies_a_hidden_default_terminal_engine() {
        let state = SharedState::new();
        let error = seed_session_with_actor(
            &state,
            "unconfigured",
            phux_config::ScrollbackLimits::default(),
            &CancellationToken::new(),
        )
        .expect_err("explicit composition is required");
        assert_eq!(error.to_string(), "no Terminal engine supplied");
        assert_eq!(state.with(|server| server.registry().terminal_count()), 0);
    }
}

/// Seed a persistent session whose pane is a no-PTY actor (no child
/// process).
#[cfg(test)]
pub(crate) fn seed_session_with_actor(
    state: &SharedState,
    name: &str,
    scrollback: phux_config::ScrollbackLimits,
    root_token: &CancellationToken,
) -> Result<phux_core::ids::ResourceId, phux_terminal_api::actor::TerminalActorError> {
    seed_session(
        state,
        name,
        None,
        scrollback,
        root_token,
        None,
        SeedOrigin::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::spawn_cwd_of;
    use std::path::PathBuf;

    /// The recorded directory is the one the child runs in: a spawn with no
    /// usable directory runs in its home, not in the server's directory.
    #[test]
    fn a_spawn_with_no_usable_directory_is_recorded_in_its_home() {
        let home = std::env::temp_dir();
        let mut cmd = phux_terminal_api::launch::LaunchCommand::new("sh");
        cmd.env("HOME", &home);
        assert_eq!(spawn_cwd_of(&cmd), Some(home.clone()));
        cmd.cwd(home.join("phux-no-such-directory"));
        assert_eq!(spawn_cwd_of(&cmd), Some(home));
        cmd.cwd("/");
        assert_eq!(spawn_cwd_of(&cmd), Some(PathBuf::from("/")));
    }
}

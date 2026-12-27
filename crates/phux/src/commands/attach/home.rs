//! What an attach with no session name opens: `defaults.attach-session`, else
//! the server's `Last`, and the name an auto-started server seeds.

use phux_config::loader as config_loader;

use crate::commands::DEFAULT_SESSION_NAME;

/// Read the seed name and startup command from the same config snapshot.
pub(crate) fn configured_seed() -> (String, Option<String>) {
    let Ok(cfg) = config_loader::load() else {
        return (DEFAULT_SESSION_NAME.to_owned(), None);
    };
    (
        resolve_template(&cfg.defaults.session_name_template),
        cfg.defaults.spawn_on_attach,
    )
}

fn resolve_template(template: &str) -> String {
    let cwd = std::env::current_dir().unwrap_or_default();
    phux_config::render_default_session_name(
        template,
        &cwd,
        &mut phux_config::NameRng::from_entropy(),
    )
}

/// The configured `defaults.session-name-template`, or
/// [`DEFAULT_SESSION_NAME`] when the config can't be loaded.
pub(crate) fn configured_session_name_template() -> String {
    config_loader::load().map_or_else(
        |_| DEFAULT_SESSION_NAME.to_owned(),
        |cfg| cfg.defaults.session_name_template,
    )
}

#[cfg(test)]
mod tests {
    use super::ConfiguredSession;
    use phux_config::{CwdInheritance, DefaultsCfg};

    use super::target_for;

    #[test]
    fn attach_session_creates_the_named_session_here_or_in_the_fixed_directory() {
        let here = Some(std::path::PathBuf::from("/work"));
        let mut defaults = DefaultsCfg::default();
        assert_eq!(target_for(&defaults, here.clone()), None);
        defaults.attach_session = Some("  ".to_owned());
        assert_eq!(target_for(&defaults, here.clone()), None);
        defaults.attach_session = Some("scratch".to_owned());
        let created = |cwd: Option<&str>| {
            Some(ConfiguredSession {
                name: "scratch".to_owned(),
                cwd: cwd.map(str::to_owned),
                startup_command: None,
            })
        };
        assert_eq!(target_for(&defaults, here.clone()), created(Some("/work")));
        // The server places it under `fixed`.
        defaults.cwd_inheritance = CwdInheritance::Fixed;
        assert_eq!(target_for(&defaults, here), created(None));
    }
}

#[cfg(test)]
mod workflow_tests;

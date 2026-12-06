//! Apply captured file defaults before constructing a window's live state.
use crate::launch::Resolved;

/// `defaults.attach-session` opens this computer's server unless a flag or
/// link named a session.
pub(super) fn launch_with_defaults(
    resolved: &Resolved,
    remote: bool,
    attach: Option<String>,
) -> Resolved {
    let mut launch = resolved.clone();
    if !remote && launch.session.is_none() {
        launch.session = attach.filter(|s| !s.trim().is_empty());
    }
    launch
}

/// Bind `[rune.keys]` and the session order; what was wrong with the keys.
pub(super) fn apply_file_keys(file: &phux_config_core::RuneCfg) -> Option<String> {
    let key_problems = crate::keys::bind(&file.keys, file.key_defaults != Some(false));
    phux_client_runtime::session_order::set_recent_first(file.recent_first.unwrap_or(false));
    (!key_problems.is_empty()).then(|| format!("[rune.keys] {}", key_problems.join("; ")))
}

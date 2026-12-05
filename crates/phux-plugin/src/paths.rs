//! Persistent identities live under the existing profile instance state, never a package.
use std::path::{Path, PathBuf};

/// Injective ASCII encoding, including case on case-insensitive filesystems.
#[must_use]
pub fn identity_component(id: &str) -> String {
    use std::fmt::Write as _;
    let mut result = String::from("id-");
    for byte in id.bytes() {
        let _ = write!(result, "{byte:02x}");
    }
    result
}

/// Stable per-plugin state under a caller-selected instance state root.
#[must_use]
pub fn plugin_state_dir(instance_state: &Path, plugin_id: &str) -> PathBuf {
    instance_state
        .join("plugin-state")
        .join(identity_component(plugin_id))
}

/// Stable per-plugin state in the current profile instance.
#[must_use]
pub fn default_plugin_state_dir(plugin_id: &str) -> PathBuf {
    plugin_state_dir(&phux_config::instance::state_dir(), plugin_id)
}

/// Legacy sidecar subdirectories stay compatible with released readers.
#[must_use]
pub fn startup_state_dir(instance_state: &Path, plugin_id: &str, startup_id: &str) -> PathBuf {
    crate::startup_log::state_dir(instance_state, plugin_id, startup_id)
}

/// Create a private state directory without modifying package contents.
///
/// # Errors
/// Reports filesystem failures and refuses development writes to production state.
pub fn create_state_dir(path: &Path) -> std::io::Result<()> {
    phux_config::production::refuse_dev_on_production_state(path).map_err(std::io::Error::other)?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path)
}

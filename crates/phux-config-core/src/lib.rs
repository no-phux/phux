//! phux-config-core: the client-neutral half of `config.toml`.
//!
//! Where the file lives, how its `extends` layers merge, the
//! tables every client reads (`[[remote]]`, `[[sessions]]`, `[[icons]]`,
//! `[organize]`),
//! and the per-user instance paths. The TUI's schema, its shipped `default.toml` and the
//! status-bar widgets live in `phux-config`, which re-exports this crate, so
//! a client that only dials (the desktop) never builds them.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod build_name;
mod client_tables;
mod error;
pub mod guard;
pub mod host_color;
pub mod instance;
pub mod known_authorities;
pub mod labs;
pub mod layer;
pub mod limits;
pub mod loader;
pub mod lua;
pub mod pane_icon;
pub mod remote;
pub mod rune;
pub mod server_bundle;
pub mod session_color;
pub mod socket;
pub mod views;

pub use client_tables::{
    ClientDefaults, ClientNotifications, ClipboardRead, ClipboardWrite, ExperimentalCfg,
    OrganizeCfg, UpdateCfg,
};
pub use error::{ConfigError, byte_offset_to_line_col, plain_message};
pub use labs::{DeveloperCfg, LabsCfg};
pub use layer::{
    ConfigProvenance, KeyOrigin, LayerSource, LoadedConfigSource, MAX_EXTENDS_DEPTH,
    loaded_config_files, loaded_config_sources,
};
pub use loader::ClientConfig;
pub use lua::LuaCfg;
pub use pane_icon::IconConfigEntry;
pub use remote::RemoteConfigEntry;
pub use rune::{RuneCfg, RuneKeys};
pub use session_color::SessionConfigEntry;

/// Whether `path` is a regular file with an execute bit (any file off Unix).
#[must_use]
pub fn is_executable(path: &std::path::Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn only_a_regular_file_with_an_execute_bit_is_executable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("tool");
        std::fs::write(&file, "").expect("write");
        assert!(!super::is_executable(&file), "a plain file is not");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(super::is_executable(&file));
        assert!(!super::is_executable(dir.path()), "a directory is not");
        assert!(!super::is_executable(&dir.path().join("missing")));
    }
}

//! The upgrade handoff's environment. Server-private: a resumed image
//! removes these once consumed, and every process an app spawns strips them.

/// Installed executable the next upgrade pins, handed to the re-exec'd image.
pub const SOURCE_EXE_ENV: &str = "PHUX_UPGRADE_SOURCE_EXE";
/// The previous image's private executable snapshot, removed on resume.
pub const SNAPSHOT_DIR_ENV: &str = "PHUX_UPGRADE_SNAPSHOT_DIR";
/// The server's explicit log level, consumed by the resumed CLI image.
pub const LOG_LEVEL_ENV: &str = "PHUX_UPGRADE_LOG_LEVEL";
/// The macOS privacy statuses the process started with, which `execve` keeps.
pub const PRIVACY_AT_START_ENV: &str = "PHUX_UPGRADE_PRIVACY_AT_START";
/// The number of the open file that has the lock of the server's store.
pub const STORE_LOCK_ENV: &str = "PHUX_UPGRADE_STORE_LOCK";

/// Every environment variable of the upgrade handoff.
pub const HANDOFF_ENV_VARS: [&str; 5] = [
    SOURCE_EXE_ENV,
    SNAPSHOT_DIR_ENV,
    LOG_LEVEL_ENV,
    PRIVACY_AT_START_ENV,
    STORE_LOCK_ENV,
];

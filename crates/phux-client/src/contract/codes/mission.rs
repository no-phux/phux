//! What `phux mission` refuses with.

/// A mission operation id was already used for a different write. Exit 1.
pub const MISSION_OPERATION_CONFLICT: &str = "mission_operation_conflict";
/// The mission database `user_version` is newer than this binary reads.
/// Exit 1.
pub const MISSION_UNSUPPORTED_SCHEMA: &str = "mission_unsupported_schema";
/// Another writer holds the mission store lock. Exit 1.
pub const MISSION_BUSY: &str = "mission_busy";
/// The mission database could not be read or written. Exit 1.
pub const MISSION_STORE: &str = "mission_store";

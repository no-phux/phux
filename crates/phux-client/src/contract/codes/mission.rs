//! What `phux mission` and the store of mail and claims refuse with.

/// There is no such mission or task. Exit 1.
pub const MISSION_NOT_FOUND: &str = "mission_not_found";
/// Another block does the task, or is being started for it. Exit 1.
pub const MISSION_ALREADY_STARTED: &str = "mission_already_started";
/// The task is done or dropped. Exit 1.
pub const MISSION_NOT_STARTABLE: &str = "mission_not_startable";
/// The title or the brief is another than the owner saw. Exit 1.
pub const MISSION_TASK_CHANGED: &str = "mission_task_changed";
/// The check of a task did not pass, so the task stays open. Exit 1.
pub const MISSION_CHECK_FAILED: &str = "mission_check_failed";
/// An operation id was already used for a different write. Exit 1.
pub const MISSION_OPERATION_CONFLICT: &str = "mission_operation_conflict";
/// The database `user_version` is newer than this binary reads. Exit 1.
pub const MISSION_UNSUPPORTED_SCHEMA: &str = "mission_unsupported_schema";
/// Another writer holds the store lock. Exit 1.
pub const MISSION_BUSY: &str = "mission_busy";
/// What was kept could not be read or written. Exit 1.
pub const MISSION_STORE: &str = "mission_store";
